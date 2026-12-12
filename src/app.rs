use crate::{
    player::{Frame, Player},
    song::{DEMO, Song},
};
use bytemuck::Zeroable;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Instant,
};

pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub path: PathBuf,
}
pub const PAGE: usize = 31;
pub struct Browser {
    pub dir: PathBuf,
    pub list: Vec<Entry>,
    pub index: usize,
    pub top: usize,
    pub search: String,
    typed: Instant,
}
impl Browser {
    fn new(dir: &Path, selected: Option<&Path>) -> std::io::Result<Self> {
        let mut list = vec![];
        for entry in fs::read_dir(dir)?.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(ty) = entry.file_type() else { continue };
            if ty.is_dir() || (ty.is_file() && name.to_ascii_lowercase().ends_with(".it")) {
                list.push(Entry {
                    name,
                    dir: ty.is_dir(),
                    size: entry.metadata().map(|v| v.len()).unwrap_or(0),
                    path,
                });
            }
        }
        list.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase()));
        if let Some(parent) = dir.parent() {
            list.insert(
                0,
                Entry {
                    name: "..".into(),
                    dir: true,
                    size: 0,
                    path: parent.into(),
                },
            )
        }
        let index = list
            .iter()
            .position(|e| Some(e.path.as_path()) == selected)
            .unwrap_or_else(|| list.iter().position(|e| !e.dir).unwrap_or(0));
        Ok(Self {
            dir: dir.into(),
            list,
            index,
            top: index.saturating_sub(PAGE / 2),
            search: String::new(),
            typed: Instant::now(),
        })
    }
    fn select(&mut self, index: usize) {
        self.index = index.min(self.list.len().saturating_sub(1));
        self.top = self
            .top
            .clamp(self.index.saturating_sub(PAGE - 1), self.index);
    }
    fn find(&mut self, c: char) {
        if self.typed.elapsed().as_millis() > 1300 {
            self.search.clear()
        }
        self.typed = Instant::now();
        if self.search.len() < 48 {
            self.search.push(c.to_ascii_lowercase())
        }
        if let Some(i) = self
            .list
            .iter()
            .position(|e| e.name.to_lowercase().starts_with(&self.search))
        {
            self.select(i)
        }
    }
}

type Loaded = mpsc::Receiver<Result<Song, &'static str>>;
pub struct App {
    pub song: Song,
    pub frame: Frame,
    pub motion: crate::motion::Motion,
    pub player: Option<Player>,
    pub selected: usize,
    pub muted: u64,
    pub solo: Option<usize>,
    pub browser: Option<Browser>,
    pub help: bool,
    pub message: String,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    module_folder: Option<PathBuf>,
    loading: Option<(PathBuf, Loaded)>,
}
fn preference(name: &str) -> PathBuf {
    home()
        .join("Library/Application Support/IT Player for Mac")
        .join(name)
}
fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/".into())
}
pub fn last() -> Option<PathBuf> {
    let path = PathBuf::from(fs::read_to_string(preference("last-module")).ok()?);
    path.is_file().then_some(path)
}
impl App {
    pub fn new() -> Self {
        let song = Song::parse(DEMO.into(), "DEMO.IT".into()).unwrap();
        let mut app = Self {
            muted: song.muted,
            song,
            player: None,
            frame: Frame::zeroed(),
            motion: Default::default(),
            selected: 0,
            solo: None,
            browser: None,
            help: false,
            message: String::new(),
            path: None,
            dirty: true,
            module_folder: fs::read_to_string(preference("module-folder"))
                .ok()
                .map(|s| PathBuf::from(s.trim_end_matches(['\r', '\n'])))
                .filter(|p| p.is_absolute()),
            loading: None,
        };
        app.reset();
        app
    }
    fn reset(&mut self) {
        self.player = None;
        self.frame = Frame::zeroed();
        self.motion = Default::default();
        let s = &mut self.frame.status;
        s.order = self.song.orders.iter().position(|&v| v < 200).unwrap_or(0) as u16;
        s.pattern = self.song.orders[s.order as usize] as u16;
        s.tempo = self.song.tempo as u16;
        s.speed = self.song.speed as u16;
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
            self.browse(&path);
            return;
        }
        self.dirty = true;
        self.help = false;
        self.message = format!(
            "Loading {:.43} ...  Esc cancels",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        let (send, rx) = mpsc::channel();
        self.loading = Some((path.clone(), rx));
        thread::spawn(move || {
            let _ = send.send(Song::read(&path));
        });
    }
    fn browse(&mut self, dir: &Path) -> bool {
        self.dirty = true;
        self.help = false;
        let selected = self
            .browser
            .as_ref()
            .map(|b| b.dir.as_path())
            .or(self.path.as_deref());
        match Browser::new(dir, selected) {
            Ok(b) => {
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
    pub fn tick(&mut self, timestamp: f64) {
        if let Some((path, rx)) = &self.loading
            && let Ok(result) = rx.try_recv()
        {
            let path = path.clone();
            match result {
                Ok(song) => {
                    self.muted = song.muted;
                    self.solo = None;
                    self.selected = 0;
                    self.song = song;
                    self.reset();
                    self.path = Some(path.clone());
                    self.browser = None;
                    self.message.clear();
                    let p = preference("last-module");
                    if let Some(dir) = p.parent()
                        && fs::create_dir_all(dir).is_ok()
                    {
                        let _ = fs::write(p, path.as_os_str().as_encoded_bytes());
                    }
                }
                Err(e) => self.message = e.into(),
            }
            self.loading = None;
            self.dirty = true;
        }
        let mut fresh = false;
        if let Some(p) = &mut self.player {
            match p.poll() {
                Ok(Some(f)) => {
                    self.frame = f;
                    fresh = true;
                    self.dirty = true;
                }
                Ok(None) => {}
                Err(e) => {
                    self.reset();
                    self.message = e.into();
                    self.dirty = true;
                }
            }
        }
        if self.player.is_some() && self.frame.status.ticks_left != 0 {
            self.motion.advance(&self.frame.status, timestamp, fresh);
            self.dirty = true;
        }
    }
    pub fn mask(&self) -> u64 {
        self.solo.map(|i| !(1 << i)).unwrap_or(self.muted)
    }
    fn mix(&mut self, solo: bool) {
        if solo {
            self.solo = if self.solo == Some(self.selected) {
                None
            } else {
                Some(self.selected)
            }
        } else {
            self.solo = None;
            self.muted ^= 1 << self.selected
        }
        if let Some(p) = &self.player {
            p.change(self.mask())
        }
    }
    pub fn click(&mut self, x: usize, y: usize, double: bool) {
        self.dirty = true;
        if self.help {
            self.help = false;
            return;
        }
        if let Some(b) = &mut self.browser {
            if (14..14 + PAGE).contains(&y) && b.top + y - 14 < b.list.len() {
                b.select(b.top + y - 14);
                if double {
                    self.key(36, 0, false)
                }
            } else if y >= 47 {
                self.key(53, 0, false)
            }
            return;
        }
        if (12..28).contains(&y) {
            self.selected = self.selected / 16 * 16 + y - 12;
            if double {
                self.mix(false)
            }
        } else if (30..47).contains(&y) && (4..76).contains(&x) {
            self.selected = self.selected / 8 * 8 + (x - 4) / 9;
        } else if y >= 48 {
            match x {
                0..=10 => self.key(101, 0, false),
                11..=20 => self.key(96, 0, false),
                21..=30 => self.key(100, 0, false),
                31..=40 => self.mix(false),
                41..=50 => self.mix(true),
                _ => self.help = true,
            }
        }
    }
    // Mac virtual key codes keep the function keys independent of keyboard layout.
    pub fn key(&mut self, key: u16, ascii: u8, option: bool) {
        self.dirty = true;
        if self.loading.is_some() && key != 101 {
            if key == 53 {
                self.loading = None;
                self.message.clear()
            }
            if key == 100 {
                self.reset()
            }
            return;
        }
        self.message.clear();
        if key == 122 || ascii == b'?' {
            self.help = !self.help;
            return;
        }
        if self.help {
            self.help = false;
            if key == 53 {
                return;
            }
        }
        match key {
            53 => {
                self.browser = None;
                return;
            }
            100 => {
                self.reset();
                return;
            }
            96 => {
                self.browser = None;
                self.reset();
                match Player::play(&self.song, self.mask(), false) {
                    Ok(p) => self.player = Some(p),
                    Err(_) => self.message = "Unable to start audio worker".into(),
                }
                return;
            }
            101 if !option => {
                self.loading = None;
                for dir in [
                    self.module_folder.clone(),
                    self.path
                        .as_deref()
                        .and_then(Path::parent)
                        .map(PathBuf::from),
                    Some(home()),
                ]
                .into_iter()
                .flatten()
                {
                    if self.browse(&dir) {
                        break;
                    }
                }
                return;
            }
            _ => {}
        }
        if let Some(b) = &mut self.browser {
            match key {
                36 | 76 => {
                    if let Some(entry) = b.list.get(b.index) {
                        let path = entry.path.clone();
                        self.load(path)
                    }
                }
                51 | 123 => {
                    if let Some(dir) = b.dir.parent() {
                        let dir = dir.to_path_buf();
                        self.browse(&dir);
                    }
                }
                126 => b.select(b.index.saturating_sub(1)),
                125 => b.select(b.index + 1),
                116 => b.select(b.index.saturating_sub(PAGE)),
                121 => b.select(b.index + PAGE),
                115 => b.select(0),
                119 => b.select(usize::MAX),
                _ if (32..127).contains(&ascii) => b.find(ascii as char),
                _ => {}
            }
            return;
        }
        match (key, ascii.to_ascii_lowercase()) {
            (126 | 123, _) => self.selected = self.selected.saturating_sub(1),
            (125 | 124, _) => self.selected = (self.selected + 1).min(63),
            (116, _) => self.selected = self.selected.saturating_sub(16),
            (121, _) => self.selected = (self.selected + 16).min(63),
            (115, _) => self.selected = 0,
            (119, _) => self.selected = 63,
            (101, _) | (_, b'm') => self.mix(false),
            (0x6D, _) if option => self.mix(true),
            (_, b's') => self.mix(true),
            (_, b' ') => self.key(if self.player.is_some() { 100 } else { 96 }, 0, false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Screen;

    #[test]
    fn solo_restores_previous_mix_across_banks() {
        let mut a = App::new();
        let original = a.mask();
        a.key(0, b'm', false);
        assert_eq!(a.mask(), original ^ 1);
        a.key(119, 0, false);
        a.key(109, 0, true);
        assert_eq!(a.mask(), !(1u64 << 63));
        Screen::new().draw(&a);
        a.key(0, b's', false);
        assert_eq!(a.mask(), original ^ 1);
        a.key(115, 0, false);
        a.key(101, 0, true);
        assert_eq!(a.mask(), original);
        a.click(6, 15, true);
        assert_eq!(a.mask(), original ^ 8);
    }
    #[test]
    fn browser_search_and_escape() {
        let mut a = App::new();
        a.module_folder = None;
        a.path = Some(Path::new(env!("OUT_DIR")).join("DEMO.IT"));
        a.key(101, 0, false);
        a.key(115, 0, false);
        a.key(0, b'd', false);
        let b = a.browser.as_ref().unwrap();
        assert_eq!(b.list[b.index].name, "DEMO.IT");
        let mut screen = Screen::new();
        screen.draw(&a);
        a.key(53, 0, false);
        assert!(a.browser.is_none());
        a.key(122, 0, false);
        screen.draw(&a);
        assert!(a.help);
        a.key(53, 0, false);
        assert!(!a.help);
        assert_eq!(a.song.title, "Low Orbit");
    }
    #[test]
    fn f9_prioritizes_the_library_and_falls_back_if_unavailable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut a = App::new();
        a.path = Some(root.join("src/other.it"));
        a.module_folder = Some(root.join("demo"));
        a.key(101, 0, false);
        assert_eq!(a.browser.as_ref().unwrap().dir, root.join("demo"));
        a.key(51, 0, false);
        assert_eq!(a.browser.as_ref().unwrap().dir, root);
        a.key(101, 0, false);
        assert_eq!(a.browser.as_ref().unwrap().dir, root.join("demo"));
        a.module_folder = Some(root.join("Cargo.toml"));
        a.key(101, 0, false);
        assert_eq!(a.browser.as_ref().unwrap().dir, root.join("src"));
        assert!(a.message.is_empty());
    }
}
