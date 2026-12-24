// The synthesizer screen (Alt-Y on the sample and instrument screens). It
// edits a patch and turns it into samples and an instrument.
use crate::{
    app::{App, View},
    fields::{self, Act, Kind, note},
    input::{Key, code, moved},
    patches::{self, preset, presets},
    player::Note,
    sample::Sample,
    screen::Screen,
    song::long,
    synth::{self, Patch, ROOTS, at},
};

pub struct Synth {
    pub open: bool,
    pub patch: Patch,
    preset: usize,
    /// Sounds to go back to, that no preset would bring back
    past: Vec<Patch>,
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
            patch: preset(0),
            preset: 0,
            past: vec![],
            zone: 3,
            from: preset(0),
            made: Default::default(),
        }
    }
}
impl Synth {
    /// The sample for the note that is shown
    fn shown(&self) -> Option<&Sample> {
        self.made[self.zone].as_ref()
    }
    /// The preset at the top of the list, which keeps the chosen one in view
    fn first(&self) -> usize {
        self.preset
            .saturating_sub(ROWS / 2)
            .min(presets().saturating_sub(ROWS))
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
        if !synth::alike(&s.from, &s.patch) {
            s.made = Default::default();
        }
        s.from = s.patch;
        if s.shown().is_some() {
            return;
        }
        s.made[s.zone] = Some(synth::sample(&s.patch, ROOTS[s.zone]));
        self.dirty = true;
    }
    /// Play the patch while a key is down. It has one voice. With portamento, a
    /// note played while another is held slides from it.
    pub fn press_synth(&mut self, code: u16, key: u8, volume: u8) {
        self.release(code);
        let glide = self.synth.patch[at::GLIDE];
        let under = self.held.iter().rev().find(|(_, n)| n.number == TRIAL);
        if let Some(&(_, n)) = under
            && glide > 0
        {
            // It keeps the sample that is sounding, as a real glide would.
            return self.hold(
                code,
                Note {
                    note: key,
                    glide,
                    ..n
                },
            );
        }
        self.synth.zone = synth::zone(key);
        self.render_synth();
        if self.ensure()
            && let (Some(p), Some(sample)) = (&self.player, self.synth.shown())
        {
            p.lend(sample, &synth::trial(&self.synth.from, self.song.tempo()));
        }
        let n = Note {
            channel: self.spare(),
            note: key,
            number: TRIAL,
            volume,
            sample: !self.song.instrument_mode(),
            glide: 0,
        };
        self.hold(code, n)
    }
    /// The key at `i` of those held came up, and `n` was its note.
    pub fn lift_synth(&mut self, i: usize, n: Note) {
        let trial = |h: &&(u16, Note)| h.1.number == TRIAL;
        if self.held[i..].iter().any(|h| trial(&h)) {
            // A later key has taken the voice over.
            return;
        }
        let glide = self.synth.patch[at::GLIDE];
        match self.held[..i].iter().rev().find(trial) {
            Some(&(_, under)) if glide > 0 => self.sound(Note { glide, ..under }),
            _ => self.lift(n),
        }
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
    /// Change the sound, keeping the old one to go back to if it was edited.
    fn new_patch(&mut self, patch: Patch) {
        let s = &mut self.synth;
        if s.patch != preset(s.preset) {
            s.past.push(s.patch);
            if s.past.len() > 100 {
                s.past.remove(0);
            }
        }
        s.patch = patch;
    }
    fn go_to_preset(&mut self, i: usize) {
        self.new_patch(preset(i));
        self.synth.preset = i;
        self.form.off();
    }
    /// A random sound from the same engine, or a variation on this one
    fn surprise(&mut self, vary: bool) {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_nanos() as u64);
        let p = &self.synth.patch;
        let made = if vary {
            patches::vary(p, seed)
        } else {
            patches::random(p, seed)
        };
        // A plain preset is worth going back to as well.
        if self.synth.patch == preset(self.synth.preset) {
            self.synth.past.push(self.synth.patch)
        }
        self.new_patch(made);
        self.form.typed.clear();
    }
    pub fn synth_key(&mut self, k: &Key) {
        if k.alt() {
            match k.lower() {
                b'y' => return self.keep_synth(),
                b'r' | b'v' => {
                    if !k.repeat {
                        self.surprise(k.lower() == b'v');
                        self.render_synth()
                    }
                    return;
                }
                _ => {}
            }
        }
        let fields = fields::synth(&self.synth.patch);
        let act = self.form.key(fields, &self.synth.patch, k);
        let typing = self
            .form
            .focus
            .is_some_and(|i| fields[i].kind == Kind::Text);
        let focused = self.form.focus.is_some();
        match act {
            Act::Set(n, v) => fields[n].set(&mut self.synth.patch, v),
            Act::Text(n, t) => fields[n].set_text(&mut self.synth.patch, &t),
            Act::None if !typing => match k.code {
                code::ESCAPE => self.synth.open = false,
                code::TAB => self.form.on(1),
                code::BACKSPACE if !focused => match self.synth.past.pop() {
                    Some(p) => self.synth.patch = p,
                    None => self.say("There is no earlier sound to go back to."),
                },
                _ if !focused && k.step(ROWS).is_some() => {
                    let by = k.step(ROWS).unwrap();
                    self.go_to_preset(moved(self.synth.preset, by, presets()))
                }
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
                "Made instrument {:02} from samples {:02} to {:02}.{}",
                self.instrument + 1,
                slots[0] + 1,
                slots[slots.len() - 1] + 1,
                if patch[at::GLIDE] > 0 {
                    "  Alt-H on F2 adds the glide."
                } else {
                    ""
                }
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
            let fields = fields::synth(&self.synth.patch);
            if let Some(i) = fields.iter().position(|f| f.y == y) {
                self.form.on(i)
            }
        } else if (LIST..LIST + ROWS).contains(&y) {
            self.go_to_preset(self.synth.first() + y - LIST);
            self.render_synth()
        }
    }
}

/// The settings end at this column. The presets start at this row.
const FIELDS: usize = 40;
const LIST: usize = 15;
/// How many presets are in view
const ROWS: usize = 9;

impl Screen {
    pub fn synth(&mut self, a: &App) {
        let s = &a.synth;
        let fields = fields::synth(&s.patch);
        self.text(1, 10, 0, "Synthesizer");
        self.form(1, 20, fields, &s.patch, &a.form);
        let count = format!("Presets  {} of {}", s.preset + 1, presets());
        self.text(43, LIST - 2, 0, &count);
        self.panel(42, LIST - 1, 37, ROWS + 2, 0);
        for (row, i) in (s.first()..presets()).take(ROWS).enumerate() {
            let on = i == s.preset;
            let y = LIST + row;
            if on {
                self.rect(42 * 8 + 2, y * 8, 292, 8, 4)
            }
            let p = preset(i);
            let color = if on { 5 } else { 3 };
            self.text(44, y, color, &synth::name(&p));
            self.text(64, y, color, &fields::synth(&p)[1].show(&p));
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
            "Alt-R V   A random sound, or vary it",
            "Backspace Back to the last sound",
            "Tab       Edit.  Shift-arrows by 8",
            "Alt-Y     Make the instrument",
            "Esc       Close",
        ]
        .iter()
        .enumerate()
        {
            self.text(43, 39 + i, 0, t)
        }
    }
}
