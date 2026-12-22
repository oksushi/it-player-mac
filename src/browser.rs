// The built-in file list, for modules, samples and instruments. Samples and
// instruments can also be taken from inside another module.
use crate::{
    input::{Key, code, moved},
    song::Song,
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Want {
    Module,
    Sample,
    Instrument,
}
#[derive(Clone, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    /// A numbered sample or instrument of the module being looked into
    Part(usize),
}
#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub path: PathBuf,
}
pub const PAGE: usize = 31;
pub struct Browser {
    pub want: Want,
    pub dir: PathBuf,
    pub inside: Option<Song>,
    pub list: Vec<Entry>,
    pub index: usize,
    pub top: usize,
    pub search: String,
    typed: Instant,
}
/// What a key asks the app to do.
pub enum Go {
    Nothing,
    Open(Entry),
    Up,
    Audition(Entry),
}
fn wanted(want: Want, name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|v| v.1.to_ascii_lowercase());
    let ext = ext.as_deref().unwrap_or("");
    match want {
        Want::Module => ext == "it",
        Want::Sample => matches!(ext, "wav" | "aif" | "aiff" | "its" | "it"),
        Want::Instrument => matches!(ext, "iti" | "it"),
    }
}
impl Browser {
    pub fn new(want: Want, dir: &Path, selected: Option<&Path>) -> std::io::Result<Self> {
        let mut list = vec![];
        for entry in fs::read_dir(dir)?.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            // Follow links, so that a linked library still shows its music.
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if meta.is_dir() || (meta.is_file() && wanted(want, &name)) {
                list.push(Entry {
                    name,
                    kind: if meta.is_dir() { Kind::Dir } else { Kind::File },
                    size: meta.len(),
                    path,
                });
            }
        }
        list.sort_by_cached_key(|e| (e.kind != Kind::Dir, e.name.to_lowercase()));
        Ok(Self::with(want, dir, list, selected))
    }
    pub fn inside(want: Want, path: &Path, song: Song) -> Self {
        let count = if want == Want::Sample {
            song.samples.len()
        } else {
            song.instruments.len()
        };
        let list = (1..=count)
            .filter_map(|n| {
                let (name, size) = if want == Want::Sample {
                    let s = &song.samples[n - 1];
                    if !s.has_data() {
                        return None;
                    }
                    let bytes = if s.wide() { 2 } else { 1 };
                    (song.sample_name(n), s.pcm.left.len() as u64 * bytes)
                } else {
                    (song.instrument_name(n), 554)
                };
                Some(Entry {
                    name: format!("{n:02} {name}"),
                    kind: Kind::Part(n),
                    size,
                    path: path.into(),
                })
            })
            .collect();
        let mut b = Self::with(want, path, list, None);
        b.inside = Some(song);
        b
    }
    fn with(want: Want, dir: &Path, mut list: Vec<Entry>, selected: Option<&Path>) -> Self {
        if let Some(parent) = dir.parent() {
            list.insert(
                0,
                Entry {
                    name: "..".into(),
                    kind: Kind::Dir,
                    size: 0,
                    path: parent.into(),
                },
            )
        }
        let index = list
            .iter()
            .position(|e| Some(e.path.as_path()) == selected)
            .or_else(|| list.iter().position(|e| e.kind != Kind::Dir))
            .unwrap_or(0);
        Self {
            want,
            dir: dir.into(),
            inside: None,
            list,
            index,
            top: index.saturating_sub(PAGE / 2),
            search: String::new(),
            typed: Instant::now(),
        }
    }
    pub fn select(&mut self, index: usize) {
        self.index = index.min(self.list.len().saturating_sub(1));
        self.top = self
            .top
            .clamp(self.index.saturating_sub(PAGE - 1), self.index);
    }
    fn searching(&self) -> bool {
        !self.search.is_empty() && self.typed.elapsed().as_millis() <= 1300
    }
    fn find(&mut self, c: char) {
        if !self.searching() {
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
    pub fn key(&mut self, k: &Key) -> Go {
        let current = self.list.get(self.index).cloned();
        if let Some(by) = k.step(PAGE) {
            if !self.list.is_empty() {
                self.select(moved(self.index, by, self.list.len()))
            }
            return Go::Nothing;
        }
        match k.code {
            _ if k.enter() => current.map_or(Go::Nothing, Go::Open),
            code::BACKSPACE | code::LEFT => Go::Up,
            code::SPACE if self.want != Want::Module && !self.searching() => {
                current.map_or(Go::Nothing, Go::Audition)
            }
            _ => {
                if let Some(c) = k.text() {
                    self.find(c as char)
                }
                Go::Nothing
            }
        }
    }
}
