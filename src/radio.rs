// Radio: random songs from the Modland archive, one after another. Songs stay
// in memory unless the listener keeps one.
use crate::{
    app::{App, Ask, View, caches, home},
    player::Frame,
    song::{Song, write_file},
};
use std::{
    fs,
    hash::{BuildHasher, Hasher},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

const SITE: &str = "https://modland.com/";
const FOLDER: &str = "Impulsetracker/";
/// Nearly every song is smaller, and larger ones would take long to arrive.
const LARGEST: usize = 10 << 20;
const LARGEST_LIST: usize = 32 << 20;
/// The archive changes slowly, so its list is only fetched this often.
const STALE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const FADE: Duration = Duration::from_secs(6);
/// Some songs never repeat exactly. Move on from those in the end.
const LONGEST: u32 = 10 * 60;
const SILENCE: Duration = Duration::from_secs(12);
const REMEMBERED: usize = 12;

/// A path in the archive, such as `Impulsetracker/Artist/title.it`
type List = Arc<Vec<String>>;

pub struct Track {
    pub artist: String,
    pub title: String,
    data: Vec<u8>,
}
impl Track {
    pub fn new(path: &str, data: Vec<u8>) -> Self {
        let mut parts = path.strip_prefix(FOLDER).unwrap_or(path).split('/');
        let artist = parts.next().unwrap_or_default();
        let title = parts.next_back().unwrap_or_default();
        Self {
            artist: artist.trim_start_matches("- ").into(),
            title: title.strip_suffix(".it").unwrap_or(title).into(),
            data,
        }
    }
    fn file(&self) -> String {
        let name = format!("{} - {}.it", self.artist, self.title);
        name.replace(['/', ':', '\\'], "-")
            .trim_start_matches('.')
            .into()
    }
}
/// A song that is ready to play
pub struct Found {
    pub track: Arc<Track>,
    pub song: Song,
}
type Job = mpsc::Receiver<(Option<List>, Result<Found, String>)>;

#[derive(Default)]
pub struct Radio {
    pub on: bool,
    list: Option<List>,
    job: Option<Job>,
    pub next: Option<Found>,
    /// Nothing is playing until the next song arrives.
    pub waiting: bool,
    history: Vec<Arc<Track>>,
    at: usize,
    fading: Option<Instant>,
    quiet: Option<Instant>,
    failed: Option<Instant>,
    failures: u32,
}
impl Radio {
    pub fn track(&self) -> Option<&Arc<Track>> {
        self.history.get(self.at)
    }
    /// The status line while the radio is on
    pub fn status(&self) -> String {
        match self.track() {
            _ if self.waiting => "Radio: finding a song on modland.com ...".into(),
            Some(t) => format!(
                "Radio: {:<38}  N next  P back  K keep  R off",
                fit(&format!("{} / {}", t.artist, t.title), 38)
            ),
            None => String::new(),
        }
    }
    /// Playback began again or stopped, so any fade is over.
    pub fn restart(&mut self) {
        self.fading = None;
        self.quiet = None;
    }
}
fn fit(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.into()
    } else {
        text.chars().take(width - 3).collect::<String>() + "..."
    }
}

fn escape(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}
/// The songs in Modland's list, which has a size and a path on each line.
fn songs(list: &str) -> Vec<String> {
    list.lines()
        .filter_map(|l| {
            let (size, path) = l.trim_end().split_once('\t')?;
            let size: usize = size.parse().ok()?;
            let ok = path.starts_with(FOLDER)
                && path.ends_with(".it")
                && path.matches('/').count() >= 2
                && !path.split('/').any(|p| p.is_empty() || p == "..")
                && size <= LARGEST;
            ok.then(|| path.to_string())
        })
        .collect()
}
/// Everything a program prints, or None if it fails or prints too much.
fn output(command: &mut Command, most: usize) -> Option<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut data = vec![];
    let read = child
        .stdout
        .take()?
        .take(most as u64 + 1)
        .read_to_end(&mut data);
    if read.is_err() || data.len() > most {
        let _ = child.kill();
    }
    (child.wait().ok()?.success() && data.len() <= most).then_some(data)
}
// macOS includes curl, so the app needs no HTTP library of its own.
fn download(path: &str, most: usize) -> Option<Vec<u8>> {
    output(
        Command::new("/usr/bin/curl")
            .args(["-q", "--silent", "--fail", "--location", "--globoff"])
            .args(["--proto", "=https", "--connect-timeout", "10"])
            .args(["--max-time", "90", "--max-filesize", &most.to_string()])
            .arg(format!("{SITE}{}", escape(path))),
        most,
    )
}
fn list(folder: &Path) -> Result<List, String> {
    let cache = folder.join("modland.txt");
    let saved = || {
        let v: Vec<String> = fs::read_to_string(&cache)
            .ok()?
            .lines()
            .map(String::from)
            .collect();
        (!v.is_empty()).then(|| Arc::new(v))
    };
    let fresh = fs::metadata(&cache)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < STALE));
    if fresh && let Some(v) = saved() {
        return Ok(v);
    }
    let get = || {
        let zip = download("allmods.zip", LARGEST_LIST)?;
        fs::create_dir_all(folder).ok()?;
        let file = folder.join("allmods.zip");
        fs::write(&file, zip).ok()?;
        let text = output(
            Command::new("/usr/bin/unzip")
                .arg("-p")
                .arg(&file)
                .arg("allmods.txt"),
            LARGEST_LIST * 4,
        );
        let _ = fs::remove_file(&file);
        let found = songs(&String::from_utf8_lossy(&text?));
        if found.is_empty() {
            return None;
        }
        let _ = write_file(&cache, found.join("\n").as_bytes());
        Some(Arc::new(found))
    };
    // An old list is better than none.
    get()
        .or_else(saved)
        .ok_or("Could not reach modland.com. Check your connection.".into())
}
fn random(below: usize) -> usize {
    let seed = std::hash::RandomState::new().build_hasher().finish();
    (seed % below as u64) as usize
}
/// Pick songs until one arrives and opens.
fn find(list: &[String]) -> Result<Found, String> {
    let mut reached = false;
    for _ in 0..3 {
        let path = &list[random(list.len())];
        let Some(data) = download(&format!("pub/modules/{path}"), LARGEST) else {
            continue;
        };
        reached = true;
        let track = Track::new(path, data);
        if let Ok(song) = Song::parse(&track.data, format!("{}.it", track.title))
            && song.playable()
        {
            return Ok(Found {
                track: Arc::new(track),
                song,
            });
        }
    }
    Err(if reached {
        "Three songs in a row would not open. Try the radio again."
    } else {
        "Could not get a song from modland.com. Check your connection."
    }
    .into())
}
/// Save a song beside the others without replacing any.
fn keep(track: &Track, folder: &Path) -> Result<String, String> {
    let fail = |e| format!("Could not save: {e}");
    fs::create_dir_all(folder).map_err(fail)?;
    let name = track.file();
    let stem = name.strip_suffix(".it").unwrap_or(&name);
    for n in 1.. {
        let name = if n == 1 {
            name.clone()
        } else {
            format!("{stem} {n}.it")
        };
        let path = folder.join(&name);
        match fs::read(&path) {
            Ok(old) if old == track.data => return Ok(format!("Already kept: {name}")),
            _ if path.exists() => continue,
            _ => {}
        }
        write_file(&path, &track.data).map_err(fail)?;
        return Ok(format!("Kept in {}", path.display()));
    }
    unreachable!()
}

impl App {
    pub fn toggle_radio(&mut self) {
        if self.radio.on {
            self.radio_off();
            self.stop();
            self.say("Radio off. This song stays open until you load another.");
        } else if self.modified() {
            self.confirm("This song has unsaved changes. Discard them?", Ask::Radio)
        } else {
            self.radio_on()
        }
    }
    pub fn radio_on(&mut self) {
        self.show(View::Info);
        self.stop();
        self.radio.on = true;
        self.radio.failures = 0;
        self.next_song();
        self.dirty = true;
    }
    /// Stop choosing songs. The current one is left alone.
    pub fn radio_off(&mut self) {
        let list = self.radio.list.take();
        self.radio = Radio {
            list,
            ..Default::default()
        };
        self.dirty = true;
    }
    /// The listener's own next and previous
    pub fn skip(&mut self, back: bool) {
        if self.radio_edited() {
            self.say("You changed this song. Save it with F10, or press R to end the radio.")
        } else if back {
            self.previous_song()
        } else {
            self.next_song()
        }
    }
    /// Go on to a later song in the history, or to a new one.
    fn next_song(&mut self) {
        let r = &mut self.radio;
        if r.at + 1 < r.history.len() {
            let to = r.at + 1;
            return self.revisit(to);
        }
        r.waiting = true;
        r.failed = None;
        if self.player.is_some() {
            self.stop()
        }
        self.tune_in()
    }
    fn previous_song(&mut self) {
        match self.radio.at.checked_sub(1) {
            Some(to) => self.revisit(to),
            None => self.say("This is the first song."),
        }
    }
    fn revisit(&mut self, to: usize) {
        let track = self.radio.history[to].clone();
        // It opened before, so it will again.
        if let Ok(song) = Song::parse(&track.data, format!("{}.it", track.title)) {
            self.radio.at = to;
            self.radio.waiting = false;
            self.play_found(song)
        }
    }
    fn tune_in(&mut self) {
        if self.radio.waiting
            && let Some(Found { track, song }) = self.radio.next.take()
        {
            let r = &mut self.radio;
            r.waiting = false;
            r.history.push(track);
            if r.history.len() > REMEMBERED {
                r.history.remove(0);
            }
            r.at = r.history.len() - 1;
            self.play_found(song)
        }
    }
    fn play_found(&mut self, song: Song) {
        self.take_song(song);
        self.play_song(0, 0)
    }
    /// Has the listener changed the song that is on?
    fn radio_edited(&self) -> bool {
        self.radio.track().is_some() && self.edited()
    }
    pub fn keep_song(&mut self) {
        let Some(track) = self.radio.track() else {
            return;
        };
        let folder = self
            .library()
            .unwrap_or_else(|| home().join("Music/IT Player for Mac"));
        let said = keep(track, &folder).unwrap_or_else(|e| e);
        self.say(said)
    }
    /// Skip a song that the player could not play. False if it is time to stop.
    pub fn radio_failed(&mut self) -> bool {
        if !self.radio.on || self.radio_edited() {
            return false;
        }
        self.radio.failures += 1;
        if self.radio.failures > 3 {
            self.radio_off();
            return false;
        }
        self.next_song();
        true
    }
    pub fn radio_tick(&mut self) {
        if !self.radio.on {
            return;
        }
        if let Some(rx) = &self.radio.job {
            let got = match rx.try_recv() {
                Ok(v) => Some(v),
                Err(mpsc::TryRecvError::Empty) => None,
                // A song broke the reader. Its thread is gone.
                Err(_) => Some((None, Err("Could not open a song.".into()))),
            };
            if let Some((list, found)) = got {
                self.radio.job = None;
                if list.is_some() {
                    self.radio.list = list
                }
                match found {
                    Ok(f) => self.radio.next = Some(f),
                    Err(e) if self.radio.waiting => {
                        self.radio_off();
                        return self.say(e);
                    }
                    // There is still time to try again before it is needed.
                    Err(_) => self.radio.failed = Some(Instant::now()),
                }
            }
        }
        // Do not pull a song away from under a question.
        if self.dialog.is_none() {
            self.tune_in()
        }
        let r = &mut self.radio;
        let rested = r.failed.is_none_or(|t| t.elapsed().as_secs() > 60);
        if r.next.is_none() && r.job.is_none() && (r.waiting || rested) && !cfg!(test) {
            let (send, rx) = mpsc::channel();
            let known = r.list.clone();
            r.job = Some(rx);
            thread::spawn(move || {
                let list = known.map_or_else(|| list(&caches()), Ok);
                let _ = send.send(match list {
                    Ok(l) => {
                        let found = find(&l);
                        (Some(l), found)
                    }
                    Err(e) => (None, Err(e)),
                });
            });
        }
        if self
            .radio
            .fading
            .is_some_and(|t| t.elapsed() > FADE + Duration::from_millis(300))
            && self.dialog.is_none()
        {
            self.move_on()
        }
    }
    /// Look at each new frame for a reason to go on to the next song.
    pub fn radio_heard(&mut self, f: &Frame, ended: bool) {
        if !self.radio.on || self.radio.waiting {
            return;
        }
        if ended {
            return self.move_on();
        }
        if f.status.mode != 1 || self.radio.fading.is_some() {
            return;
        }
        // Silence means nothing when the listener has muted something.
        let mixed = self.solo.is_some() || self.muted != self.song.muted();
        if mixed || f.scope.iter().any(|v| v.unsigned_abs() > 8) {
            self.radio.quiet = None;
            self.radio.failures = 0;
        } else if self.radio.quiet.get_or_insert_with(Instant::now).elapsed() > SILENCE {
            return self.move_on();
        }
        if (f.status.repeated != 0 || f.seconds >= LONGEST) && !self.radio_edited() {
            self.radio.fading = Some(Instant::now());
            if let Some(p) = &self.player {
                p.fade(FADE)
            }
        }
    }
    fn move_on(&mut self) {
        self.radio.restart();
        if self.dialog.is_some() {
            // Try again once the question is answered.
            self.radio.fading = Some(Instant::now());
            return;
        }
        if self.radio_edited() {
            self.radio_off();
            return self.say("Radio off, because you changed this song.");
        }
        self.next_song()
    }
    /// Where songs are kept: the fixed library, if there is one.
    fn library(&self) -> Option<PathBuf> {
        self.module_folder.clone().filter(|p| p.is_dir())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_becomes_safe_addresses() {
        let text = "10\tAce Tracker/a/b.am\r\n\
            20\tImpulsetracker/8bitbubsy/fgpc #9-9 (nes cover).it\r\n\
            30\tImpulsetracker/A/coop-B/two.it\n\
            99999999\tImpulsetracker/A/huge.it\n\
            5\tImpulsetracker/../secret.it\nnonsense\n";
        let v = songs(text);
        assert_eq!(v.len(), 2);
        assert_eq!(
            escape(&v[0]),
            "Impulsetracker/8bitbubsy/fgpc%20%239-9%20%28nes%20cover%29.it"
        );
        let t = Track::new(&v[1], vec![]);
        assert_eq!((&t.artist[..], &t.title[..]), ("A", "two"));
        let unknown = Track::new("Impulsetracker/- unknown/x.it", vec![]);
        assert_eq!(unknown.artist, "unknown");
    }
    #[test]
    fn kept_songs_replace_nothing() {
        let dir = std::env::temp_dir().join(format!("radio-{}", std::process::id()));
        let path = "Impulsetracker/A:B/..x.it";
        let first = Track::new(path, vec![1]);
        assert!(keep(&first, &dir).unwrap().contains("A-B - ..x.it"));
        assert!(keep(&first, &dir).unwrap().starts_with("Already"));
        let other = keep(&Track::new(path, vec![2]), &dir).unwrap();
        assert!(other.contains("..x 2.it"), "{other}");
        assert_eq!(fs::read(dir.join("A-B - ..x.it")).unwrap(), [1]);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn long_names_leave_room_for_the_keys() {
        let mut r = Radio {
            on: true,
            ..Default::default()
        };
        let path = format!("Impulsetracker/{}/{}.it", "a".repeat(60), "b".repeat(60));
        r.history.push(Arc::new(Track::new(&path, vec![])));
        assert!(r.status().len() <= 78 && r.status().ends_with("R off"));
    }
    #[test]
    #[ignore = "uses the network"]
    fn archive_answers() {
        let dir = std::env::temp_dir().join(format!("radio-list-{}", std::process::id()));
        let songs = list(&dir).unwrap();
        assert!(songs.len() > 20_000);
        // The second time it comes from the cache, without a download.
        let start = Instant::now();
        assert_eq!(list(&dir).unwrap().len(), songs.len());
        assert!(start.elapsed().as_secs() < 1);
        let f = find(&songs).unwrap();
        println!("{} / {}: {}", f.track.artist, f.track.title, f.song.title());
        fs::remove_dir_all(dir).unwrap();
    }
}
