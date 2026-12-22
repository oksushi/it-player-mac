use crate::{
    browser::{Browser, Entry, Go, Kind, Want},
    export,
    fields::Form,
    input::{ALT, CMD, CTRL, Key, code},
    midi::{self, Input, Midi},
    pattern::Editor,
    player::{Frame, Mode, Note, Player},
    sample,
    song::{self, DEMO, Song},
};
use bytemuck::Zeroable;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed, mpsc},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Info,
    Pattern,
    Samples,
    Instruments,
    Orders,
    Vars,
    Message,
    Midi,
}
/// A question on the screen, and what to do with its answer.
#[derive(Clone)]
pub enum Ask {
    Discard(Option<PathBuf>),
    Rows,
    BlockVolume,
    Amplify,
    Resize(bool),
    Swap,
    Exchange,
    Replace,
    CopyInstrument,
    Instruments,
    Host(usize),
    Slices,
    SliceRows,
    Radio,
}
pub struct Dialog {
    pub title: String,
    /// The number being typed. Without one the question is yes or no.
    pub text: Option<String>,
    pub fresh: bool,
    ask: Ask,
}
/// Something only AppKit can do. The numbers are shared with window.m.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Request {
    Save(String),
    ExportLive,
    ExportWav(String),
    SaveSample(String),
    SaveInstrument(String),
    Reveal(PathBuf),
}
impl Request {
    pub fn code(&self) -> (i32, String) {
        match self {
            Self::Save(s) => (1, s.clone()),
            Self::ExportLive => (2, String::new()),
            Self::ExportWav(s) => (3, s.clone()),
            Self::SaveSample(s) => (4, s.clone()),
            Self::SaveInstrument(s) => (5, s.clone()),
            Self::Reveal(p) => (6, p.to_string_lossy().into()),
        }
    }
}
/// Menu commands. The numbers are shared with window.m.
pub mod command {
    pub const NEW: i32 = 1;
    pub const SAVE: i32 = 2;
    pub const SAVE_AS: i32 = 3;
    pub const EXPORT_LIVE: i32 = 4;
    pub const EXPORT_WAV: i32 = 5;
    pub const UNDO: i32 = 6;
    pub const REDO: i32 = 7;
    pub const CUT: i32 = 8;
    pub const COPY: i32 = 9;
    pub const PASTE: i32 = 10;
    pub const MARK_ALL: i32 = 11;
    pub const MUTE: i32 = 12;
    pub const SOLO: i32 = 13;
    pub const RADIO: i32 = 14;
    /// 20 to 27 show each view in turn.
    pub const VIEW: i32 = 20;
    /// 101 to 112 press a function key.
    pub const FUNCTION: i32 = 100;
}
const VIEWS: [View; 8] = [
    View::Info,
    View::Pattern,
    View::Samples,
    View::Instruments,
    View::Orders,
    View::Vars,
    View::Message,
    View::Midi,
];

struct Snapshot {
    song: Song,
    revision: u64,
}
type Loaded = mpsc::Receiver<Result<Song, &'static str>>;
type Exported = Result<PathBuf, String>;
pub struct App {
    pub song: Song,
    pub frame: Frame,
    pub motion: crate::motion::Motion,
    pub player: Option<Player>,
    pub view: View,
    pub selected: usize,
    pub muted: u64,
    pub solo: Option<usize>,
    pub browser: Option<Browser>,
    pub help: bool,
    pub message: String,
    pub dialog: Option<Dialog>,
    pub request: Option<Request>,
    pub path: Option<PathBuf>,
    pub dirty: bool,

    pub editor: Editor,
    pub form: Form,
    pub sample: usize,
    pub chop: Option<crate::chop::Chop>,
    pub synth: crate::synth_screen::Synth,
    pub radio: crate::radio::Radio,
    pub instrument: usize,
    /// General, volume, panning, pitch
    pub tab: usize,
    /// The part of the instrument screen below its settings
    pub lower: bool,
    pub node: usize,
    pub map_row: usize,
    pub map_sample: bool,
    pub order: usize,
    pub channel_volume: bool,
    pub on_channels: bool,
    pub typed: String,
    pub caret: usize,
    pub midi: Arc<Midi>,
    pub midi_ok: bool,
    pub settings: [u8; 4],

    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    merge: u64,
    revision: u64,
    newest: u64,
    saved: u64,
    saved_mute: u64,
    backed_up: HashSet<PathBuf>,
    held: Vec<(u16, Note)>,
    used: Instant,
    pub module_folder: Option<PathBuf>,
    sample_folder: Option<PathBuf>,
    loading: Option<(PathBuf, Loaded)>,
    exporting: Option<(mpsc::Receiver<String>, mpsc::Receiver<Exported>)>,
}
fn preference(name: &str) -> PathBuf {
    if cfg!(test) {
        // Tests never see the real preferences.
        return Path::new("/dev/null").join(name);
    }
    home()
        .join("Library/Application Support/IT Player for Mac")
        .join(name)
}
fn remember(name: &str, value: &[u8]) {
    if cfg!(test) {
        return;
    }
    let p = preference(name);
    if let Some(dir) = p.parent()
        && fs::create_dir_all(dir).is_ok()
    {
        let _ = fs::write(p, value);
    }
}
/// For what can be fetched again
pub fn caches() -> PathBuf {
    home().join("Library/Caches/IT Player for Mac")
}
pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/".into())
}
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}
fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
/// A name for a save panel, without characters that Finder would reject.
fn suggest(name: &str, fallback: &str, ext: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c == '/' || c == ':' { '-' } else { c })
        .collect();
    let name = name.trim();
    let name = if name.is_empty() { fallback } else { name };
    format!("{name}.{ext}")
}
pub fn last() -> Option<PathBuf> {
    let path = PathBuf::from(fs::read_to_string(preference("last-module")).ok()?);
    path.is_file().then_some(path)
}
impl App {
    pub fn new() -> Self {
        let song = Song::parse(DEMO, "DEMO.IT".into()).unwrap();
        let mut settings = [0; 4];
        if let Ok(text) = fs::read_to_string(preference("midi")) {
            for (s, v) in settings.iter_mut().zip(text.split_whitespace()) {
                *s = v.parse().unwrap_or(0)
            }
        }
        let mut app = Self {
            muted: song.muted(),
            song,
            player: None,
            frame: Frame::zeroed(),
            motion: Default::default(),
            view: View::Info,
            selected: 0,
            solo: None,
            browser: None,
            help: false,
            message: String::new(),
            dialog: None,
            request: None,
            path: None,
            dirty: true,
            editor: Default::default(),
            form: Default::default(),
            sample: 0,
            chop: None,
            synth: Default::default(),
            radio: Default::default(),
            instrument: 0,
            tab: 0,
            lower: false,
            node: 0,
            map_row: 60,
            map_sample: false,
            order: 0,
            channel_volume: false,
            on_channels: false,
            typed: String::new(),
            caret: 0,
            midi: Arc::new(Midi::new()),
            midi_ok: false,
            settings,
            undo: vec![],
            redo: vec![],
            merge: 0,
            revision: 0,
            newest: 0,
            saved: 0,
            saved_mute: 0,
            backed_up: HashSet::new(),
            held: vec![],
            used: Instant::now(),
            module_folder: fs::read_to_string(preference("module-folder"))
                .ok()
                .map(|s| PathBuf::from(s.trim_end_matches(['\r', '\n'])))
                .filter(|p| p.is_absolute()),
            sample_folder: None,
            loading: None,
            exporting: None,
        };
        app.adopt();
        app
    }
    /// Start the MIDI ports once the app has a window.
    pub fn connect(&mut self) {
        self.midi_ok = self.midi.open(self.settings[2] != 0);
        self.apply_settings();
    }
    pub fn apply_settings(&mut self) {
        self.midi.out.store(self.settings[0], Relaxed);
        self.midi.clock.store(self.settings[1] != 0, Relaxed);
        if self.settings[0] == midi::OUT_OFF {
            self.midi.silence()
        }
    }
    pub fn change_settings(&mut self, settings: [u8; 4]) {
        let listen = settings[2] != self.settings[2];
        self.settings = settings;
        self.apply_settings();
        if listen && self.midi_ok {
            self.midi.open(settings[2] != 0);
        }
        remember("midi", settings.map(|v| v.to_string()).join(" ").as_bytes());
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.message = text.into();
        self.dirty = true;
    }
    pub fn number(&mut self, title: &str, value: &str, ask: Ask) {
        self.dialog = Some(Dialog {
            title: title.into(),
            text: Some(value.into()),
            fresh: true,
            ask,
        })
    }
    pub fn confirm(&mut self, title: &str, ask: Ask) {
        self.dialog = Some(Dialog {
            title: title.into(),
            text: None,
            fresh: false,
            ask,
        })
    }

    // The document
    pub fn modified(&self) -> bool {
        self.revision != self.saved || self.muted != self.saved_mute
    }
    /// Has the song itself changed, apart from what is muted?
    pub fn edited(&self) -> bool {
        self.revision != self.saved
    }
    /// Every change to the song goes through here, so that all of them can be
    /// undone and heard at once. Equal nonzero `merge` values undo together.
    pub fn edit(&mut self, merge: u64, f: impl FnOnce(&mut Song)) -> bool {
        let old = self.song.clone();
        f(&mut self.song);
        self.dirty = true;
        if self.song.same(&old) {
            // Drop any needless copies.
            self.song = old;
            return false;
        }
        if let Some(p) = &self.player {
            p.sync(&old, &self.song)
        }
        if merge == 0 || self.merge != merge {
            self.undo.push(Snapshot {
                song: old,
                revision: self.revision,
            });
            self.trim();
        }
        self.merge = merge;
        self.redo.clear();
        self.newest += 1;
        self.revision = self.newest;
        true
    }
    /// Bound the undo history by count and by the audio that only it holds.
    fn trim(&mut self) {
        let mut bytes = 0;
        let mut newer = &self.song;
        let mut keep = 0;
        for s in self.undo.iter().rev().take(100) {
            for (i, a) in s.song.samples.iter().enumerate() {
                let shared = newer
                    .samples
                    .get(i)
                    .is_some_and(|b| Arc::ptr_eq(&a.pcm, &b.pcm));
                if !shared {
                    bytes += a.pcm.left.len() * 2 * if a.pcm.right.is_some() { 2 } else { 1 };
                }
            }
            if keep > 0 && bytes > 512 << 20 {
                break;
            }
            keep += 1;
            newer = &s.song;
        }
        self.undo.drain(..self.undo.len() - keep);
    }
    pub fn step_history(&mut self, back: bool) {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(s) = from.pop() else {
            return self.say(if back {
                "There is nothing to undo."
            } else {
                "There is nothing to redo."
            });
        };
        let old = std::mem::replace(&mut self.song, s.song);
        // Names belong to the file, not to its history.
        self.song.file.clone_from(&old.file);
        self.song.warning.clone_from(&old.warning);
        if let Some(p) = &self.player {
            p.sync(&old, &self.song)
        }
        to.push(Snapshot {
            song: old,
            revision: self.revision,
        });
        self.revision = s.revision;
        self.merge = 0;
        self.form.off();
        self.typed.clear();
        self.caret = self.caret.min(self.song.message.len());
        self.settle();
        self.say(if back { "Undone." } else { "Redone." });
    }
    /// Take a newly loaded or created song as the document.
    fn adopt(&mut self) {
        self.muted = self.song.muted();
        self.solo = None;
        self.selected = 0;
        self.editor = Editor {
            view: self.editor.view,
            octave: self.editor.octave,
            clip: std::mem::take(&mut self.editor.clip),
            follow: self.editor.follow,
            ..Default::default()
        };
        self.form.off();
        (self.sample, self.instrument, self.order) = (0, 0, 0);
        (self.node, self.caret, self.lower) = (0, 0, false);
        self.typed.clear();
        self.undo.clear();
        self.redo.clear();
        self.merge = 0;
        self.newest += 1;
        self.revision = self.newest;
        self.saved = self.revision;
        self.saved_mute = self.muted;
        self.held.clear();
        self.chop = None;
        self.synth.open = false;
        self.player = None;
        self.rest();
        self.editor.pattern = self.frame.status.pattern as usize;
    }
    /// Make a song that has no file the document.
    pub fn take_song(&mut self, song: Song) {
        self.song = song;
        self.path = None;
        self.message.clear();
        self.adopt();
    }
    /// Show the start of the song while nothing plays.
    fn rest(&mut self) {
        self.frame = Frame::zeroed();
        self.motion = Default::default();
        self.dirty = true;
        self.resting();
    }
    fn resting(&mut self) {
        let s = &mut self.frame.status;
        let first = self.song.orders.iter().position(|&v| v < 200).unwrap_or(0);
        s.order = first as u16;
        s.pattern = self
            .song
            .orders
            .get(first)
            .copied()
            .filter(|&v| v < 200)
            .unwrap_or(0) as u16;
        s.tempo = self.song.tempo() as u16;
        s.speed = self.song.speed() as u16;
        s.row = 0;
        s.ticks_left = 0;
    }

    // Files
    /// Open anything dropped on the window or chosen in Finder.
    pub fn open(&mut self, path: PathBuf) {
        match extension(&path).as_str() {
            "wav" | "aif" | "aiff" | "its" => {
                self.show(View::Samples);
                self.import(Want::Sample, &path)
            }
            "iti" => {
                self.show(View::Instruments);
                self.import(Want::Instrument, &path)
            }
            _ => self.load(path),
        }
    }
    pub fn load(&mut self, path: PathBuf) {
        if self
            .loading
            .as_ref()
            .is_some_and(|(pending, _)| pending == &path)
        {
            return;
        }
        self.loading = None;
        if path.is_dir() {
            self.browse(Want::Module, &path);
            return;
        }
        if self.modified() {
            return self.confirm(
                "This song has unsaved changes. Discard them?",
                Ask::Discard(Some(path)),
            );
        }
        self.read(path)
    }
    fn read(&mut self, path: PathBuf) {
        self.radio_off();
        self.help = false;
        self.say(format!(
            "Loading {:.43} ...  Esc cancels",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        let (send, rx) = mpsc::channel();
        self.loading = Some((path.clone(), rx));
        thread::spawn(move || {
            let _ = send.send(Song::read(&path));
        });
    }
    fn blank(&mut self) {
        self.radio_off();
        self.song = Song::blank();
        self.path = None;
        self.browser = None;
        self.adopt();
        self.show(View::Pattern);
        self.say("New song. Load samples with F3 and Return, then enter notes here.");
    }
    fn browse(&mut self, want: Want, dir: &Path) -> bool {
        self.dirty = true;
        self.help = false;
        let selected = self
            .browser
            .as_ref()
            .map(|b| b.dir.as_path())
            .or(self.path.as_deref());
        match Browser::new(want, dir, selected) {
            Ok(b) => {
                if want != Want::Module {
                    self.sample_folder = Some(dir.into())
                }
                self.browser = Some(b);
                self.message.clear();
                true
            }
            Err(_) => {
                self.message = "Cannot read this folder. Use Cmd+O to open in Finder.".into();
                false
            }
        }
    }
    pub fn browse_for(&mut self, want: Want) {
        self.loading = None;
        self.browser = None;
        let recent = if want == Want::Module {
            None
        } else {
            self.sample_folder.clone()
        };
        let beside = self
            .path
            .as_deref()
            .and_then(Path::parent)
            .map(PathBuf::from);
        for dir in [recent, self.module_folder.clone(), beside, Some(home())]
            .into_iter()
            .flatten()
        {
            if self.browse(want, &dir) {
                break;
            }
        }
    }
    fn browser_key(&mut self, k: &Key) {
        let Some(b) = &mut self.browser else { return };
        let want = b.want;
        match b.key(k) {
            Go::Nothing => {}
            Go::Up => {
                if let Some(dir) = b.dir.parent() {
                    let dir = dir.to_path_buf();
                    self.browse(want, &dir);
                }
            }
            Go::Open(e) => match (e.kind, want) {
                (Kind::Dir, _) => {
                    self.browse(want, &e.path);
                }
                (Kind::File, Want::Module) => self.load(e.path),
                (Kind::File, _) if extension(&e.path) == "it" => match Song::read(&e.path) {
                    Ok(s) => self.browser = Some(Browser::inside(want, &e.path, s)),
                    Err(e) => self.say(e),
                },
                (Kind::File, _) => {
                    self.browser = None;
                    self.import(want, &e.path)
                }
                (Kind::Part(n), _) => {
                    let Some(from) = self.browser.take().and_then(|b| b.inside) else {
                        return;
                    };
                    if want == Want::Sample {
                        self.take_sample(from.samples[n - 1].clone())
                    } else {
                        // Go through the file format to gather its samples.
                        let data = sample::export_iti(&from.instruments[n - 1], &from.samples);
                        self.take_instrument(&data)
                    }
                }
            },
            Go::Audition(e) => self.audition(&e),
        }
    }
    fn audition(&mut self, e: &Entry) {
        let found = match e.kind {
            Kind::Dir => return,
            Kind::Part(n) => {
                let Some(from) = self.browser.as_ref().and_then(|b| b.inside.as_ref()) else {
                    return;
                };
                if self.browser.as_ref().unwrap().want == Want::Sample {
                    Ok(from.samples[n - 1].clone())
                } else {
                    let at = from.instruments[n - 1][0x41 + 120] as usize;
                    at.checked_sub(1)
                        .and_then(|i| from.samples.get(i))
                        .cloned()
                        .ok_or("This instrument has no sample at C-5")
                }
            }
            Kind::File if extension(&e.path) == "it" => return,
            Kind::File if extension(&e.path) == "iti" => song::read_file(&e.path)
                .and_then(|b| sample::import_iti(&b))
                .and_then(|(v, s)| {
                    (v[0x41 + 120] as usize)
                        .checked_sub(1)
                        .and_then(|i| s.into_iter().nth(i))
                        .ok_or("This instrument has no sample at C-5")
                }),
            Kind::File => {
                song::read_file(&e.path).and_then(|b| sample::import(&b, &file_name(&e.path)))
            }
        };
        match found {
            Ok(s) => {
                if self.hear(&s) {
                    self.say("Playing at C-5.")
                }
            }
            Err(e) => self.say(e),
        }
    }
    /// Play a sample that need not be in the song.
    pub fn hear(&mut self, s: &sample::Sample) -> bool {
        if self.ensure()
            && let Some(p) = &self.player
        {
            p.audition(s, self.spare());
            return true;
        }
        false
    }
    fn import(&mut self, want: Want, path: &Path) {
        let data = match song::read_file(path) {
            Ok(v) => v,
            Err(e) => return self.say(e),
        };
        if want == Want::Instrument {
            return self.take_instrument(&data);
        }
        match sample::import(&data, &file_name(path)) {
            Ok(s) => self.take_sample(s),
            Err(e) => self.say(e),
        }
    }
    fn take_sample(&mut self, s: sample::Sample) {
        let i = self.sample;
        self.edit(0, |song| *song.sample_mut(i) = s);
        self.say(format!("Loaded sample {:02}.", i + 1));
        let n = i as u8 + 1;
        let used = self
            .song
            .instruments
            .iter()
            .any(|v| (0..120).any(|k| v[0x41 + k * 2] == n));
        if self.song.instrument_mode() && !used {
            self.confirm("Create an instrument for this sample?", Ask::Host(i));
        }
    }
    fn take_instrument(&mut self, data: &[u8]) {
        let (mut ins, samples) = match sample::import_iti(data) {
            Ok(v) => v,
            Err(e) => return self.say(e),
        };
        // Its samples go into slots that hold neither audio nor a name.
        let empty: Vec<usize> = (0..99)
            .filter(|&i| {
                self.song
                    .samples
                    .get(i)
                    .is_none_or(|s| !s.has_data() && self.song.sample_name(i + 1).is_empty())
            })
            .take(samples.len())
            .collect();
        if empty.len() < samples.len() {
            return self.say("There are not enough empty sample slots.");
        }
        let v = Arc::make_mut(&mut ins);
        for k in 0..120 {
            if let Some(n) = (v[0x41 + k * 2] as usize).checked_sub(1) {
                v[0x41 + k * 2] = empty.get(n).map_or(0, |&i| i as u8 + 1);
            }
        }
        let at = self.instrument;
        self.edit(0, |song| {
            for (s, i) in samples.into_iter().zip(empty) {
                *song.sample_mut(i) = s;
            }
            *song.instrument_mut(at) = *ins;
        });
        self.say(if self.song.instrument_mode() {
            format!("Loaded instrument {:02}.", at + 1)
        } else {
            format!(
                "Loaded instrument {:02}. Turn instruments on with Control on F12.",
                at + 1
            )
        });
    }
    /// What AppKit should ask for. A save panel is about the current song, so
    /// the radio must not change it behind the panel.
    pub fn take_request(&mut self) -> Option<Request> {
        let r = self.request.take();
        if r.as_ref().is_some_and(|r| !matches!(r, Request::Reveal(_))) {
            self.radio_off()
        }
        r
    }
    pub fn save(&mut self) {
        match self.path.clone() {
            Some(p) => self.save_to(&p),
            None => self.save_as(),
        }
    }
    pub fn save_as(&mut self) {
        let name = match &self.path {
            Some(p) => file_name(p),
            None => suggest(&self.song.title(), "Untitled", "it"),
        };
        self.request = Some(Request::Save(name));
    }
    pub fn save_to(&mut self, path: &Path) {
        let path = if extension(path) == "it" {
            path.to_path_buf()
        } else {
            let mut p = path.as_os_str().to_owned();
            p.push(".it");
            p.into()
        };
        let mut song = self.song.clone();
        song.set_muted(self.muted);
        let result = song.save(false).map_err(String::from).and_then(|data| {
            // Keep what was there before this session changed it.
            if path.is_file() && !self.backed_up.contains(&path) {
                let mut backup = path.as_os_str().to_owned();
                backup.push(".bak");
                fs::copy(&path, backup).map_err(|e| format!("Could not back up the file: {e}"))?;
            }
            song::write_file(&path, &data).map_err(|e| format!("Could not save: {e}"))
        });
        match result {
            Ok(()) => {
                self.backed_up.insert(path.clone());
                self.song.file = file_name(&path);
                self.song.warning = None;
                self.saved = self.revision;
                self.saved_mute = self.muted;
                remember("last-module", path.as_os_str().as_encoded_bytes());
                self.say(format!("Saved {:.60}", self.song.file));
                self.path = Some(path);
            }
            Err(e) => self.say(e),
        }
    }
    /// AppKit's answer to a request.
    pub fn chosen(&mut self, code: i32, path: PathBuf) {
        self.dirty = true;
        let written = |r: std::io::Result<()>| match r {
            Ok(()) => format!("Saved {:.60}", file_name(&path)),
            Err(e) => format!("Could not save: {e}"),
        };
        match code {
            1 => self.save_to(&path),
            2 | 3 => self.export(code == 2, path),
            4 => {
                let Some(s) = self.song.samples.get(self.sample) else {
                    return;
                };
                let data = if extension(&path) == "its" {
                    sample::export_its(s)
                } else {
                    sample::export_wav(s)
                };
                let text = written(song::write_file(&path, &data));
                self.say(text)
            }
            5 => {
                let Some(v) = self.song.instruments.get(self.instrument) else {
                    return;
                };
                let data = sample::export_iti(v, &self.song.samples);
                let text = written(song::write_file(&path, &data));
                self.say(text)
            }
            _ => {}
        }
    }
    fn export(&mut self, live: bool, path: PathBuf) {
        let (say, progress) = mpsc::channel();
        let (done, result) = mpsc::channel();
        let (song, mask) = (self.song.clone(), self.mask());
        self.exporting = Some((progress, result));
        self.say("Exporting ...");
        thread::spawn(move || {
            let r = if live {
                export::ableton(&song, mask, &path, &say)
            } else {
                export::wav(&song, mask, &path).map(|_| path)
            };
            let _ = done.send(r);
        });
    }
    fn start_export(&mut self, live: bool) {
        if self.exporting.is_some() {
            return self.say("An export is already running.");
        }
        if !self.song.playable() {
            return self.say("The order list is empty. Add a pattern to it on F11 first.");
        }
        self.request = Some(if live {
            Request::ExportLive
        } else {
            Request::ExportWav(suggest(&self.song.title(), "Song", "wav"))
        });
    }

    // Playing
    pub fn playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.mode != Mode::Stop)
    }
    pub fn ensure(&mut self) -> bool {
        self.used = Instant::now();
        if cfg!(test) {
            // Tests have no worker program and should not make a sound.
            return false;
        }
        if self.player.is_none() {
            match Player::open(&self.song, self.mask(), false, Some(self.midi.clone())) {
                Ok(p) => self.player = Some(p),
                Err(e) => self.say(format!("Unable to start audio: {e}")),
            }
        }
        self.player.is_some()
    }
    fn start(&mut self, mode: Mode, order: usize, pattern: usize, row: usize) {
        self.loading = None;
        self.radio.restart();
        self.rest();
        self.held.clear();
        if self.ensure()
            && let Some(p) = &mut self.player
        {
            p.play(mode, order, pattern, row)
        }
    }
    pub fn play_song(&mut self, order: usize, row: usize) {
        if !self.song.playable() {
            return self.say("The order list is empty. Add a pattern to it on F11.");
        }
        self.start(Mode::Song, order, 0, row)
    }
    pub fn play_pattern(&mut self, pattern: usize, row: usize) {
        self.start(Mode::Pattern, 0, pattern, row)
    }
    pub fn stop(&mut self) {
        self.radio.restart();
        self.rest();
        self.held.clear();
        self.used = Instant::now();
        if let Some(p) = &mut self.player {
            p.play(Mode::Stop, 0, 0, 0)
        }
    }
    pub fn order_of(&self, pattern: usize) -> Option<usize> {
        let is = |&v: &u8| v as usize == pattern;
        if self.song.orders.get(self.order).is_some_and(is) {
            Some(self.order)
        } else {
            self.song.orders.iter().position(is)
        }
    }
    fn play_from(&mut self, pattern: usize, row: usize) {
        match self.order_of(pattern) {
            Some(order) => self.play_song(order, row),
            // Not in the song yet, so only this pattern can play.
            None => self.play_pattern(pattern, row),
        }
    }
    /// A channel for trying sounds that no mute will hide.
    pub fn spare(&self) -> u8 {
        let mask = self.mask();
        (0..64).rev().find(|i| mask >> i & 1 == 0).unwrap_or(63)
    }
    pub fn sound(&mut self, note: Note) {
        if self.ensure()
            && let Some(p) = &self.player
        {
            p.note(note)
        }
    }
    /// Play while a key is down. `code` finds it again when it comes up.
    pub fn press(&mut self, code: u16, note: u8, volume: u8, sample: bool) {
        self.release(code);
        let number = if sample {
            self.sample + 1
        } else {
            self.instrument + 1
        };
        // Give each held key a channel, so that chords work.
        let mask = self.mask();
        let channel = (0..64)
            .rev()
            .find(|&c| mask >> c & 1 == 0 && !self.held.iter().any(|(_, n)| n.channel == c))
            .unwrap_or(63);
        let n = Note {
            channel,
            note,
            number: number as u8,
            volume,
            sample,
        };
        self.hold(code, n)
    }
    pub fn hold(&mut self, code: u16, n: Note) {
        self.sound(n);
        self.held.push((code, n));
    }
    pub fn release(&mut self, code: u16) {
        while let Some(i) = self.held.iter().position(|h| h.0 == code) {
            let (_, n) = self.held.remove(i);
            self.lift(n)
        }
    }
    fn lift(&mut self, n: Note) {
        if n.number == crate::synth_screen::TRIAL {
            if let Some(note) = self.end_synth() {
                self.sound(Note { note, ..n })
            }
            return;
        }
        let i = (n.number as usize).saturating_sub(1);
        let note = if n.sample || !self.song.instrument_mode() {
            match self.song.samples.get(i).map(|s| s.head[18]) {
                Some(f) if f & 32 != 0 && f & 16 == 0 => 255,
                Some(f) if f & 48 != 0 => 254,
                // One-shot samples ring out.
                _ => return,
            }
        } else {
            match self.song.instruments.get(i) {
                Some(v) if v[0x130] & 1 == 0 && v[0x14] == 0 && v[0x15] == 0 => 254,
                _ => 255,
            }
        };
        self.sound(Note { note, ..n })
    }
    fn midi_input(&mut self, input: Input) {
        self.dirty = true;
        match input {
            Input::On(note, velocity) => {
                let volume = (velocity as u16 * 64 / 127) as u8;
                if note >= 120 {
                    return;
                }
                if self.view == View::Pattern && self.dialog.is_none() && self.browser.is_none() {
                    self.release(1000 + note as u16);
                    self.enter_note(note, Some(volume), 1000 + note as u16);
                    self.settle();
                } else if self.synth.open && self.browser.is_none() {
                    self.press_synth(1000 + note as u16, note, volume)
                } else {
                    let sample = self.view != View::Instruments && !self.song.instrument_mode()
                        || self.view == View::Samples;
                    self.press(1000 + note as u16, note, volume, sample)
                }
            }
            Input::Off(note) => self.release(1000 + note as u16),
            Input::Start if self.settings[3] != 0 => self.play_song(0, 0),
            Input::Stop if self.settings[3] != 0 && self.playing() => self.stop(),
            _ => {}
        }
    }

    pub fn tick(&mut self, timestamp: f64) {
        if let Some((path, rx)) = &self.loading
            && let Ok(result) = rx.try_recv()
        {
            let path = path.clone();
            self.loading = None;
            self.dirty = true;
            match result {
                Ok(song) => {
                    self.song = song;
                    self.adopt();
                    self.path = Some(path.clone());
                    self.browser = None;
                    self.message.clear();
                    remember("last-module", path.as_os_str().as_encoded_bytes());
                }
                Err(e) => self.message = e.into(),
            }
        }
        if let Some((progress, result)) = &self.exporting {
            let news = progress.try_iter().last();
            let done = result.try_recv().ok();
            if let Some(text) = news {
                self.say(text)
            }
            if let Some(r) = done {
                self.exporting = None;
                match r {
                    Ok(p) => {
                        self.say(format!("Exported {:.60}", file_name(&p)));
                        self.request = Some(Request::Reveal(p));
                    }
                    Err(e) => self.say(e),
                }
            }
        }
        for input in midi::received() {
            self.midi_input(input)
        }
        self.radio_tick();
        let mut fresh = false;
        let polled = self.player.as_mut().map(Player::poll);
        match polled {
            Some(Ok(Some(f))) => {
                let was = self.frame.status.voices != 0 || self.frame.scope.iter().any(|&v| v != 0);
                self.frame = f;
                fresh = true;
                let ended = f.status.mode == 0 && self.playing();
                if f.status.mode == 0 {
                    let p = self.player.as_mut().unwrap();
                    if p.mode != Mode::Stop {
                        p.mode = Mode::Stop;
                        self.motion = Default::default();
                    }
                    self.resting();
                    self.dirty |= was || f.status.voices != 0;
                    // An open stream keeps the Mac awake, so let it go.
                    if f.status.voices != 0 || !self.held.is_empty() {
                        self.used = Instant::now()
                    } else if self.used.elapsed() > Duration::from_secs(60) {
                        self.player = None
                    }
                } else {
                    self.dirty = true;
                    if self.following() {
                        self.editor.pattern = f.status.pattern as usize;
                        self.editor.row = f.status.row as usize;
                        self.settle();
                    }
                }
                self.radio_heard(&f, ended);
            }
            Some(Err(e)) => {
                self.player = None;
                self.rest();
                self.held.clear();
                if !self.radio_failed() {
                    self.say(e)
                }
            }
            _ => {}
        }
        if self.player.is_some()
            && (self.playing() && self.frame.status.ticks_left != 0
                || self.frame.status.voices != 0
                || (0..64).any(|i| self.motion.level(i) > 0.5))
        {
            self.motion.advance(&self.frame.status, timestamp, fresh);
            self.dirty = true;
        }
    }
    pub fn mask(&self) -> u64 {
        self.solo.map(|i| !(1 << i)).unwrap_or(self.muted)
    }
    /// The channel that mute and solo act on.
    fn aimed(&self) -> usize {
        match self.view {
            View::Pattern => self.editor.channel,
            _ => self.selected,
        }
    }
    pub fn mix(&mut self, solo: bool) {
        let i = self.aimed();
        if solo {
            self.solo = if self.solo == Some(i) { None } else { Some(i) }
        } else {
            self.solo = None;
            self.muted ^= 1 << i
        }
        if let Some(p) = &self.player {
            p.change(self.mask())
        }
    }

    // Instrument numbers that the pattern uses
    pub fn current(&self) -> u8 {
        let i = if self.song.instrument_mode() {
            self.instrument
        } else {
            self.sample
        };
        i as u8 + 1
    }
    pub fn set_current(&mut self, number: u8) {
        let i = (number.clamp(1, 99) - 1) as usize;
        if self.song.instrument_mode() {
            self.instrument = i
        } else {
            self.sample = i
        }
    }

    // Input
    pub fn show(&mut self, view: View) {
        if view != self.view || self.browser.is_some() || self.help {
            self.browser = None;
            self.help = false;
            self.form.off();
            self.typed.clear();
            self.chop = None;
            self.synth.open = false;
            self.merge = 0;
            self.view = view;
        }
        self.dirty = true;
        self.settle();
    }
    pub fn command(&mut self, id: i32) {
        self.dirty = true;
        if self.loading.is_some() || self.dialog.is_some() {
            return;
        }
        self.message.clear();
        let editing = self.view == View::Pattern && self.browser.is_none() && !self.help;
        match id {
            command::NEW if self.modified() => self.confirm(
                "This song has unsaved changes. Discard them?",
                Ask::Discard(None),
            ),
            command::NEW => self.blank(),
            command::SAVE => self.save(),
            command::SAVE_AS => self.save_as(),
            command::EXPORT_LIVE | command::EXPORT_WAV => {
                self.start_export(id == command::EXPORT_LIVE)
            }
            command::UNDO | command::REDO => self.step_history(id == command::UNDO),
            command::CUT | command::COPY if editing => self.copy_block(id == command::CUT),
            command::PASTE if editing => self.paste_block(crate::block::Paste::Overwrite),
            command::MARK_ALL if editing => {
                let rows = self.song.rows(self.editor.pattern);
                self.editor.mark = Some([(0, 0), (rows - 1, 63)])
            }
            command::RADIO => self.toggle_radio(),
            command::MUTE | command::SOLO => self.mix(id == command::SOLO),
            101..=112 => self.press_key(Key {
                code: code::F[(id - command::FUNCTION) as usize],
                ..Default::default()
            }),
            20..=27 => self.show(VIEWS[(id - command::VIEW) as usize]),
            _ => {}
        }
    }
    fn answer(&mut self, ask: Ask, yes: bool, value: i64) {
        match ask {
            Ask::Discard(path) if yes => match path {
                Some(p) => self.read(p),
                None => self.blank(),
            },
            Ask::Discard(_) => {}
            Ask::Instruments => self.enable_instruments(yes),
            _ if !yes => {}
            Ask::Radio => self.radio_on(),
            Ask::Host(sample) => self.host_sample(sample),
            Ask::Rows => {
                let p = self.editor.pattern;
                if (1..=200).contains(&value) {
                    self.edit(0, |s| {
                        crate::block::set_rows(s.pattern_mut(p), value as usize)
                    });
                    self.settle();
                } else {
                    self.say("A pattern can have 1 to 200 rows.")
                }
            }
            Ask::Slices | Ask::SliceRows => self.chop_answer(ask, value),
            Ask::BlockVolume => self.amplify_block(value.min(200)),
            _ => self.sample_answer(ask, value),
        }
    }
    fn dialog_key(&mut self, k: &Key) {
        let Some(mut d) = self.dialog.take() else {
            return;
        };
        if k.code == code::ESCAPE {
            return;
        }
        let Some(text) = &mut d.text else {
            return match k.lower() {
                b'y' => self.answer(d.ask, true, 0),
                b'n' => self.answer(d.ask, false, 0),
                _ if k.enter() => self.answer(d.ask, true, 0),
                _ => self.dialog = Some(d),
            };
        };
        if k.enter() {
            if let Ok(v) = text.parse() {
                self.answer(d.ask, true, v)
            }
            return;
        }
        if k.code == code::BACKSPACE {
            text.pop();
        } else if let Some(c) = k.digit()
            && (text.len() < 9 || d.fresh)
        {
            if d.fresh {
                text.clear()
            }
            text.push((b'0' + c) as char);
        }
        d.fresh = false;
        self.dialog = Some(d);
    }
    pub fn key_up(&mut self, code: u16) {
        if code == u16::MAX {
            // The window lost the keyboard, so no more keys will come up.
            for (_, n) in std::mem::take(&mut self.held) {
                self.lift(n)
            }
        }
        self.release(code);
        self.render_synth()
    }
    pub fn press_key(&mut self, k: Key) {
        self.dirty = true;
        if self.dialog.is_some() {
            return self.dialog_key(&k);
        }
        let f = code::F.iter().skip(1).position(|&c| c == k.code);
        let f = f.map_or(0, |i| i + 1);
        if self.loading.is_some() && !(f == 9 && !k.alt()) {
            if k.code == code::ESCAPE {
                self.loading = None;
                self.message.clear()
            }
            if f == 8 {
                self.stop()
            }
            return;
        }
        self.message.clear();
        if f != 0 {
            return self.function(f, &k);
        }
        if k.mods & (CTRL | CMD) != 0 && k.mods & ALT == 0 {
            let id = match k.lower() {
                b's' => command::SAVE,
                b'n' if self.view != View::Message => command::NEW,
                b'z' if k.shift() => command::REDO,
                b'z' => command::UNDO,
                b'y' => command::REDO,
                _ if k.code == code::BACKSPACE && self.form.focus.is_none() => command::UNDO,
                _ => 0,
            };
            if id != 0 {
                return self.command(id);
            }
        }
        if self.help {
            self.help = false;
            if k.code == code::ESCAPE {
                return;
            }
        }
        if self.browser.is_some() {
            if k.code == code::ESCAPE {
                self.browser = None
            } else {
                self.browser_key(&k)
            }
            return;
        }
        // Typing goes to the message and to text fields, not to shortcuts.
        if k.ch == b'?' && self.view != View::Message && self.form.focus.is_none() {
            self.help = true;
            return;
        }
        match self.view {
            View::Info => self.info_key(&k),
            View::Pattern => self.pattern_key(&k),
            View::Samples => self.samples_key(&k),
            View::Instruments => self.instruments_key(&k),
            View::Orders => self.orders_key(&k),
            View::Vars => self.vars_key(&k),
            View::Message => self.message_key(&k),
            View::Midi => self.midi_key(&k),
        }
    }
    fn function(&mut self, f: usize, k: &Key) {
        match f {
            1 if k.shift() => self.show(View::Midi),
            1 => self.help ^= true,
            2 if self.view == View::Pattern && self.browser.is_none() && !self.help => {
                let rows = self.song.rows(self.editor.pattern).to_string();
                self.number("Rows in this pattern (1-200)", &rows, Ask::Rows)
            }
            2 => self.show(View::Pattern),
            3 => self.show(View::Samples),
            4 => {
                if self.view == View::Instruments && self.browser.is_none() && !self.help {
                    self.set_tab((self.tab + 1) % 4)
                } else {
                    self.show(View::Instruments)
                }
            }
            5 => {
                let elsewhere = self.view != View::Info || self.browser.is_some();
                self.show(View::Info);
                if !(elsewhere && self.playing()) || k.ctrl() {
                    self.play_song(0, 0)
                }
            }
            6 if k.shift() => {
                let order = if self.view == View::Pattern {
                    self.order_of(self.editor.pattern).unwrap_or(self.order)
                } else {
                    self.order
                };
                self.play_song(order, 0)
            }
            6 => {
                let row = if k.ctrl() { self.editor.row } else { 0 };
                self.play_pattern(self.editor.pattern, row)
            }
            7 if k.ctrl() => {
                let here = (self.editor.pattern, self.editor.row);
                let e = &mut self.editor;
                e.play_mark = if e.play_mark == Some(here) {
                    None
                } else {
                    Some(here)
                };
            }
            7 => {
                let (p, r) = self
                    .editor
                    .play_mark
                    .unwrap_or((self.editor.pattern, self.editor.row));
                self.play_from(p, r)
            }
            8 => self.stop(),
            9 if k.alt() => self.mix(false),
            9 if k.shift() => self.show(View::Message),
            9 => self.browse_for(Want::Module),
            10 if k.alt() => self.mix(true),
            10 => self.save_as(),
            11 => {
                if self.view == View::Orders && self.browser.is_none() && !self.help {
                    self.channel_volume ^= true
                } else {
                    self.show(View::Orders)
                }
            }
            12 => self.show(View::Vars),
            _ => {}
        }
    }
    fn info_key(&mut self, k: &Key) {
        if let Some(by) = k.step(16) {
            self.selected = crate::input::moved(self.selected, by, 64);
            return;
        }
        if !k.plain() {
            return;
        }
        let status = &self.frame.status;
        let (order, pattern, row) = (
            status.order as usize,
            status.pattern as usize,
            status.row as usize,
        );
        match (k.code, k.lower()) {
            (code::LEFT, _) => self.selected = self.selected.saturating_sub(1),
            (code::RIGHT, _) => self.selected = (self.selected + 1).min(63),
            (code::SPACE, _) => {
                if !k.repeat {
                    if self.playing() {
                        self.stop()
                    } else {
                        self.play_song(0, 0)
                    }
                }
            }
            (_, b'm') if !k.repeat => self.mix(false),
            (_, b's') if !k.repeat => self.mix(true),
            (_, b'r') if !k.repeat => self.toggle_radio(),
            (_, b'n') if !k.repeat && self.radio.on => self.skip(false),
            (_, b'p') if !k.repeat && self.radio.on => self.skip(true),
            (_, b'k') if !k.repeat && self.radio.on => self.keep_song(),
            (_, b'g') => {
                self.show(View::Pattern);
                (self.editor.pattern, self.editor.row) = (pattern, row);
                (self.editor.channel, self.order) = (self.selected, order);
                self.settle()
            }
            (_, b'+' | b'=') if self.playing() => {
                let next = self.song.orders.iter().skip(order + 1);
                if let Some(i) = next.clone().position(|&v| v < 200) {
                    self.play_song(order + 1 + i, 0)
                }
            }
            (_, b'-') if self.playing() => {
                let before = &self.song.orders[..order.min(self.song.orders.len())];
                let i = before.iter().rposition(|&v| v < 200).unwrap_or(order);
                self.play_song(i, 0)
            }
            _ => {}
        }
    }
    /// The mouse, in pixels of the 640 by 400 picture.
    pub fn click(&mut self, px: usize, py: usize, double: bool) {
        self.dirty = true;
        let (x, y) = (px / 8, py / 8);
        if self.dialog.is_some() || self.loading.is_some() {
            return;
        }
        if self.help {
            self.help = false;
            return;
        }
        if y >= 48
            && let Some(id) = crate::screen::tab_at(x)
        {
            return self.command(id);
        }
        if let Some(b) = &mut self.browser {
            let page = crate::browser::PAGE;
            if (14..14 + page).contains(&y) && b.top + y - 14 < b.list.len() {
                b.select(b.top + y - 14);
                if double {
                    self.press_key(Key {
                        code: code::RETURN,
                        ..Default::default()
                    })
                }
            }
            return;
        }
        self.merge = 0;
        match self.view {
            View::Info if (12..28).contains(&y) => {
                self.selected = self.selected / 16 * 16 + y - 12;
                if double {
                    self.mix(false)
                }
            }
            View::Info if (30..47).contains(&y) && (4..76).contains(&x) => {
                self.selected = self.selected / 8 * 8 + (x - 4) / 9;
            }
            View::Info => {}
            View::Pattern if y == 12 && x >= 4 => {
                let (width, fit) = crate::pattern::VIEWS[self.editor.view];
                if (x - 4) / width < fit {
                    self.editor.channel = self.editor.left + (x - 4) / width;
                    if double {
                        self.mix(false)
                    }
                }
            }
            View::Pattern => self.pattern_click(px, py, false),
            _ => self.list_click(px, py, double),
        }
    }
    pub fn drag(&mut self, px: usize, py: usize) {
        if self.dialog.is_some() || self.browser.is_some() || self.help {
            return;
        }
        self.dirty = true;
        match self.view {
            View::Pattern => self.pattern_click(px, py, true),
            View::Instruments if !self.synth.open => self.envelope_drag(px, py),
            View::Samples => self.chop_drag(px),
            _ => {}
        }
    }
    #[cfg(test)]
    pub fn set_library(&mut self, dir: PathBuf) {
        self.module_folder = Some(dir)
    }
    #[cfg(test)]
    pub fn put_note(&mut self, note: u8) {
        self.enter_note(note, None, 0)
    }
}
