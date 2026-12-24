// Offline rendering, and a folder that lines up in Ableton Live or any DAW.
// Each render is its own process because the C engine keeps global state.
use crate::{
    player::{END, Engine, Event, OFF, ON, ROW, Status},
    sample::{export_wav, wav_header},
    song::{Song, temporary, write_file},
};
use bytemuck::Zeroable;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::Sender,
};

const RATE: usize = 44100;
const TAIL: usize = RATE * 2;
const LONGEST: usize = RATE * 60 * 60;
const BLOCK: usize = 1024;

/// The song once through, then two seconds for the last notes to fade.
/// Event offsets count from the start of the file.
fn render(song: &Song, mask: u64) -> Result<(Vec<i16>, Vec<Event>), &'static str> {
    if !song.playable() {
        return Err("The order list has no patterns to export");
    }
    let mut engine = Engine::start(song, RATE as u32, mask)?;
    engine.play_once();
    let mut pcm = vec![];
    let mut events: Vec<Event> = vec![];
    let mut status = Status::zeroed();
    let mut end = None;
    while pcm.len() / 2 < end.map_or(LONGEST, |e| e + TAIL) {
        let start = pcm.len();
        pcm.resize(start + BLOCK * 2, 0);
        engine.render(&mut pcm[start..], &mut status);
        for e in engine.events() {
            let offset = e.offset + start as u32 / 2;
            if e.kind == END {
                end = Some(offset as usize);
            }
            if matches!(e.kind, ON | OFF | ROW | END) {
                events.push(Event { offset, ..*e });
            }
        }
        // The order list can turn out to be unplayable once it is running.
        if end.is_none() && status.mode == 0 {
            end = Some(pcm.len() / 2);
        }
    }
    let end = end.unwrap_or(LONGEST);
    pcm.resize((end + TAIL) * 2, 0);
    for (i, v) in pcm[end * 2..].iter_mut().enumerate() {
        *v = (*v as i64 * (TAIL - i / 2) as i64 / TAIL as i64) as i16;
    }
    Ok((pcm, events))
}

/// `--render <mask> <file.wav>`: a song on stdin, events on stdout. The audio
/// goes to a temporary file, since a sandboxed process cannot rename it.
pub fn worker(mask: &str, file: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut data = vec![];
    std::io::stdin().read_to_end(&mut data)?;
    let song = Song::parse(&data, String::new())?;
    let mut file = fs::File::create(temporary(file, std::process::id()))?;
    crate::sandbox::enter()?;
    let (pcm, events) = render(&song, u64::from_str_radix(mask, 16)?)?;
    let mut out = wav_header(RATE, 2, 16, pcm.len() * 2);
    out.extend(pcm.iter().flat_map(|v| v.to_le_bytes()));
    file.write_all(&out)?;
    std::io::stdout().write_all(bytemuck::cast_slice(&events))?;
    Ok(())
}
/// A renderer, and the file it is making
type Job = (Child, PathBuf);
fn spawn(song: &[u8], mask: u64, file: &Path) -> std::io::Result<Job> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--render")
        .arg(format!("{mask:x}"))
        .arg(file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    // The worker reads everything before it writes, so this cannot deadlock.
    child.stdin.take().unwrap().write_all(song)?;
    Ok((child, file.into()))
}
fn collect((child, file): Job) -> Result<Vec<Event>, String> {
    let made = temporary(&file, child.id());
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() || fs::rename(&made, &file).is_err() {
        let _ = fs::remove_file(&made);
        return Err("The renderer stopped. Check the order list and disk space.".into());
    }
    Ok(out
        .stdout
        .as_chunks::<16>()
        .0
        .iter()
        .map(|b| bytemuck::pod_read_unaligned(b))
        .collect())
}

pub fn wav(song: &Song, mask: u64, file: &Path) -> Result<(), String> {
    let data = song.save(true)?;
    collect(spawn(&data, mask, file).map_err(|e| e.to_string())?).map(|_| ())
}

/// Tempo of the typical beat, to the two decimals that Live displays.
fn tempo(events: &[Event], beat: usize) -> f64 {
    let rows: Vec<u32> = events
        .iter()
        .filter(|e| e.kind == ROW)
        .map(|e| e.offset)
        .collect();
    let mut beats: Vec<u32> = rows
        .iter()
        .step_by(beat)
        .zip(rows.iter().skip(beat).step_by(beat))
        .map(|(a, b)| b - a)
        .collect();
    if beats.is_empty() {
        return 125.;
    }
    beats.sort_unstable();
    (60. * RATE as f64 / beats[beats.len() / 2] as f64 * 100.).round() / 100.
}

/// A MIDI message and its time in ticks
type Timed = (u32, [u8; 3]);

fn variable(out: &mut Vec<u8>, v: u32) {
    for k in (0..4).rev() {
        if k == 0 || v >> (7 * k) != 0 {
            out.push((v >> (7 * k)) as u8 & 127 | if k == 0 { 0 } else { 128 });
        }
    }
}
fn track(name: &str, mut notes: Vec<Timed>, end: u32) -> Vec<u8> {
    // At the same instant, end old notes before starting new ones.
    notes.sort_by_key(|n| (n.0, n.1[0] & 0x10));
    let mut b = vec![0, 0xFF, 3];
    variable(&mut b, name.len() as u32);
    b.extend(name.as_bytes());
    let mut last = 0;
    for (at, m) in notes {
        variable(&mut b, at - last);
        b.extend(m);
        last = at;
    }
    variable(&mut b, end.max(last) - last);
    b.extend([0xFF, 0x2F, 0]);
    let mut out = b"MTrk".to_vec();
    out.extend((b.len() as u32).to_be_bytes());
    out.extend(b);
    out
}
fn label(song: &Song, e: &Event) -> (u8, String) {
    if e.instrument != 0 && song.instrument_mode() {
        (
            e.instrument,
            format!(
                "{:02} {}",
                e.instrument,
                song.instrument_name(e.instrument as usize)
            ),
        )
    } else {
        (
            e.sample,
            format!("{:02} {}", e.sample, song.sample_name(e.sample as usize)),
        )
    }
}
/// One MIDI track per instrument or sample. Times follow the rendered audio.
fn midi_file(song: &Song, events: &[Event], bpm: f64) -> Vec<u8> {
    const PPQ: f64 = 960.;
    let ticks = |frame: u32| (frame as f64 / RATE as f64 * bpm / 60. * PPQ).round() as u32;
    let last = events
        .iter()
        .find(|e| e.kind == END)
        .or(events.last())
        .map_or(0, |e| e.offset);
    let end = ticks(last);
    let mut tracks: BTreeMap<u8, (String, Vec<Timed>)> = BTreeMap::new();
    let mut held: BTreeMap<(u8, u8, u8), u8> = BTreeMap::new();
    for e in events {
        let key = (e.host, e.midi, e.note);
        match e.kind {
            ON => {
                let (number, name) = label(song, e);
                held.insert(key, number);
                let t = tracks.entry(number).or_insert((name, vec![]));
                t.1.push((ticks(e.offset), [0x90, e.note, e.velocity]));
            }
            OFF => {
                if let Some(t) = held.remove(&key).and_then(|n| tracks.get_mut(&n)) {
                    t.1.push((ticks(e.offset.min(last)), [0x80, e.note, 64]));
                }
            }
            _ => {}
        }
    }
    for ((_, _, note), number) in held {
        if let Some(t) = tracks.get_mut(&number) {
            t.1.push((end, [0x80, note, 64]));
        }
    }
    let mut out = b"MThd\0\0\0\x06\0\x01".to_vec();
    out.extend((tracks.len() as u16 + 1).to_be_bytes());
    out.extend((PPQ as u16).to_be_bytes());
    let micros = (60e6 / bpm).round() as u32;
    let mut head = vec![0, 0xFF, 0x51, 3];
    head.extend(&micros.to_be_bytes()[1..]);
    head.extend([0, 0xFF, 0x58, 4, 4, 2, 24, 8, 0, 0xFF, 0x2F, 0]);
    out.extend(b"MTrk");
    out.extend((head.len() as u32).to_be_bytes());
    out.extend(head);
    for (_, (name, notes)) in tracks {
        out.extend(track(name.trim_end(), notes, end));
    }
    out
}

fn clean(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " -_()&+".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// A folder that does not exist yet, so an export never replaces older work.
pub fn fresh(parent: &Path, name: &str) -> PathBuf {
    let base = match clean(name) {
        s if s.is_empty() => "Song".into(),
        s => s,
    };
    (1..)
        .map(|n| {
            parent.join(if n == 1 {
                base.clone()
            } else {
                format!("{base} {n}")
            })
        })
        .find(|p| !p.exists())
        .unwrap()
}

/// Full mix, aligned stems, MIDI and samples in one new folder.
pub fn ableton(
    song: &Song,
    mask: u64,
    parent: &Path,
    say: &Sender<String>,
) -> Result<PathBuf, String> {
    let fail = |e: std::io::Error| format!("Export failed: {e}");
    let data = song.save(true)?;
    let folder = fresh(parent, &format!("{} for Live", song.title()));
    fs::create_dir_all(&folder).map_err(fail)?;
    let _ = say.send("Exporting the full mix ...".into());
    let events = collect(spawn(&data, mask, &folder.join("Full mix.wav")).map_err(fail)?)?;
    let bpm = tempo(&events, song.beat());

    let stems = folder.join("Stems");
    fs::create_dir_all(&stems).map_err(fail)?;
    let mut channels: BTreeMap<u8, BTreeMap<String, usize>> = BTreeMap::new();
    for e in events.iter().filter(|e| e.kind == ON && e.midi == 0) {
        *channels
            .entry(e.host)
            .or_default()
            .entry(label(song, e).1)
            .or_default() += 1;
    }
    let total = channels.len();
    let mut work: Vec<_> = channels
        .iter()
        .map(|(&ch, names)| {
            // Name each stem after what plays most in that channel.
            let name = names.iter().max_by_key(|(_, n)| **n).map_or("", |(s, _)| s);
            let name = clean(name.get(3..).unwrap_or(""));
            let file = format!("Channel {:02} {name}", ch + 1);
            (
                mask | !(1u64 << ch),
                stems.join(format!("{}.wav", file.trim_end())),
            )
        })
        .collect();
    work.reverse();
    let jobs = std::thread::available_parallelism()
        .map_or(2, |n| n.get() / 2)
        .clamp(1, 6);
    let mut running: std::collections::VecDeque<Job> = Default::default();
    let mut done = 0;
    while !work.is_empty() || !running.is_empty() {
        while running.len() < jobs
            && let Some((mask, file)) = work.pop()
        {
            running.push_back(spawn(&data, mask, &file).map_err(fail)?);
        }
        if let Some(child) = running.pop_front() {
            collect(child)?;
            done += 1;
            let _ = say.send(format!("Exported {done} of {total} channel stems ..."));
        }
    }

    write_file(&folder.join("Notes.mid"), &midi_file(song, &events, bpm)).map_err(fail)?;
    let samples = folder.join("Samples");
    fs::create_dir_all(&samples).map_err(fail)?;
    for (i, s) in song.samples.iter().enumerate().filter(|v| v.1.has_data()) {
        let name = format!("{:02} {}", i + 1, clean(&song.sample_name(i + 1)));
        write_file(
            &samples.join(format!("{}.wav", name.trim_end())),
            &export_wav(s),
        )
        .map_err(fail)?;
    }
    let text = format!(
        "{title}\n\nTempo: {bpm:.2} BPM\n\n\
        1. Set the Live Set's tempo to {bpm:.2} before adding anything.\n\
        2. Put the files from Stems on separate audio tracks, all starting at 1.1.1.\n\
        \u{20}  Turn Warp off on each clip. Together they match Full mix.wav.\n\
        3. Notes.mid has one track for each instrument. Its notes line up with the stems\n\
        \u{20}  at the same tempo. Load the matching file from Samples in a Simpler.\n\
        \u{20}  The samples are tuned so that C-5 in the tracker is MIDI note 60.\n\n\
        Tracker effects such as slides and vibrato are in the audio but not in the MIDI.\n\
        If the song changes tempo, the MIDI follows the audio rather than Live's grid.\n",
        title = song.title()
    );
    write_file(&folder.join("Read me.txt"), text.as_bytes()).map_err(fail)?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::DEMO;

    fn event(kind: u8, offset: usize, note: u8) -> Event {
        Event {
            kind,
            offset: offset as u32,
            note,
            sample: 1,
            velocity: 100,
            ..Event::zeroed()
        }
    }
    #[test]
    fn midi_uses_the_rendered_tempo() {
        let song = Song::parse(DEMO, "".into()).unwrap();
        // 125 BPM, four rows of 5292 frames each beat, with one slow beat.
        let mut events: Vec<_> = (0..16).map(|i| event(ROW, i * 5292, 0)).collect();
        events.push(event(ROW, 16 * 5292 + 999, 0));
        events.push(event(ON, 21168, 60));
        events.push(event(OFF, 42336, 60));
        let bpm = tempo(&events, 4);
        assert_eq!(bpm, 125.);
        let b = midi_file(&song, &events, bpm);
        assert_eq!(&b[8..14], [0, 1, 0, 2, 3, 0xC0]);
        assert!(b.windows(6).any(|w| w == [0xFF, 0x51, 3, 7, 0x53, 0]));
        // One beat of 960 ticks before the note, and one while it is held.
        assert!(
            b.windows(10)
                .any(|w| w == [0x87, 0x40, 0x90, 60, 100, 0x87, 0x40, 0x80, 60, 64])
        );
    }
    #[test]
    fn exports_never_reuse_a_folder() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(fresh(dir, "a/../b"), dir.join("a b"));
        assert_eq!(fresh(dir, "src"), dir.join("src 2"));
        assert_eq!(fresh(dir, "??"), dir.join("Song"));
    }
}
