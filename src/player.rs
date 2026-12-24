use crate::{
    midi::Midi,
    song::{LIMIT, PCM_LIMIT, Row, Song, pack},
};
use bytemuck::{Pod, Zeroable};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct Channel {
    pub sample: u8,
    pub note: u8,
    pub volume: u8,
    pub pan: u8,
}
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct Status {
    pub order: u16,
    pub pattern: u16,
    pub row: u16,
    pub speed: u16,
    pub tempo: u16,
    pub voices: u16,
    pub ticks_left: u16,
    pub tick_phase: u16,
    /// 0 idle, 1 song, 2 pattern
    pub mode: u16,
    pub serial: u16,
    pub global: u16,
    pub instruments: [u16; 64],
    unused: u16,
    pub channel: [Channel; 64],
}
const _: () = assert!(size_of::<Status>() == 408);

pub const ON: u8 = 1;
pub const OFF: u8 = 2;
pub const CLOCK: u8 = 3;
pub const START: u8 = 4;
pub const STOP: u8 = 5;
pub const ROW: u8 = 6;
pub const END: u8 = 7;
/// A note, clock or row from the replayer. `midi` is 1-16 when the instrument
/// itself is routed to MIDI and 0 when the note also sounds in the mixer.
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
#[repr(C)]
pub struct Event {
    pub offset: u32,
    pub kind: u8,
    pub host: u8,
    pub midi: u8,
    pub note: u8,
    pub velocity: u8,
    pub sample: u8,
    pub instrument: u8,
    pub program: u8,
    pub bank: u16,
    pub row: u16,
}
const _: () = assert!(size_of::<Event>() == 16);
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Timed {
    nanos: u64,
    event: Event,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct Frame {
    pub status: Status,
    pub seconds: u32,
    pub scope: [i16; 256],
}
unsafe extern "C" {
    fn it_start(data: *mut u8, size: u32, rate: u32) -> bool;
    fn it_render(out: *mut i16, frames: i32, mask: u64, state: *mut Status);
    fn it_events(out: *mut *const Event) -> u32;
    fn it_play(mode: i32, order: u16, pattern: u16, row: u16, serial: u16);
    fn it_once();
    fn it_note(channel: u8, note: u8, number: u8, volume: u8, sample: bool, glide: u8);
    fn it_set_header(data: *const u8);
    fn it_set_orders(data: *const u8);
    fn it_set_macros(data: *const u8, size: u32);
    fn it_set_pattern(index: u8, rows: u16, data: *mut u8);
    fn it_set_sample(index: u8, header: *const u8, data: *mut u8);
    fn it_set_instrument(index: u8, data: *const u8);
    fn clock_gettime_nsec_np(clock: i32) -> u64;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Stop,
    Song,
    Pattern,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Note {
    pub channel: u8,
    pub note: u8,
    /// Sample or instrument number, counting from one.
    pub number: u8,
    /// Above 64 uses the sample's own volume.
    pub volume: u8,
    /// Play a sample directly even when the song uses instruments.
    pub sample: bool,
    /// Slide from the note that is sounding, as Gxx does, unless this is 0.
    pub glide: u8,
}

/// The C engine keeps its state in globals, so one process may make one.
pub struct Engine {
    // Live edits swap their memory in here, so nothing is freed while in use.
    patterns: Vec<Vec<u8>>,
    samples: Vec<Vec<u8>>,
    mask: u64,
}
/// A change prepared off the audio thread. Applying it never allocates.
enum Change {
    Mask(u64),
    Play([u16; 5]),
    Note(Note),
    Header(Vec<u8>),
    Orders(Vec<u8>),
    Macros(Vec<u8>),
    Pattern(u8, u16, Vec<u8>),
    Sample(u8, Vec<u8>, Vec<u8>),
    Instrument(u8, Vec<u8>),
}
impl Engine {
    pub fn start(song: &Song, rate: u32, mask: u64) -> Result<Self, &'static str> {
        // Only called once in a dedicated process, before its stream is built.
        let mut data = song.save(true)?;
        if !unsafe { it_start(data.as_mut_ptr(), data.len() as u32, rate) } {
            return Err("Could not load IT module");
        }
        Ok(Self {
            patterns: vec![vec![]; 200],
            samples: vec![vec![]; 100],
            mask,
        })
    }
    fn apply(&mut self, change: &mut Change) {
        // Lengths are checked when the change is received.
        unsafe {
            match change {
                Change::Mask(m) => self.mask = *m,
                Change::Play([mode, order, pattern, row, serial]) => {
                    it_play(*mode as i32, *order, *pattern, *row, *serial)
                }
                Change::Note(n) => {
                    it_note(n.channel, n.note, n.number, n.volume, n.sample, n.glide)
                }
                Change::Header(b) => it_set_header(b.as_ptr()),
                Change::Orders(b) => it_set_orders(b.as_ptr()),
                Change::Macros(b) => it_set_macros(b.as_ptr(), b.len() as u32),
                Change::Pattern(i, rows, b) => {
                    let slot = &mut self.patterns[*i as usize];
                    std::mem::swap(slot, b);
                    it_set_pattern(*i, *rows, slot.as_mut_ptr());
                }
                Change::Sample(i, head, b) => {
                    let slot = &mut self.samples[*i as usize];
                    let data = if b.is_empty() {
                        std::ptr::null_mut()
                    } else {
                        std::mem::swap(slot, b);
                        slot.as_mut_ptr()
                    };
                    it_set_sample(*i, head.as_ptr(), data);
                }
                Change::Instrument(i, b) => it_set_instrument(*i, b.as_ptr()),
            }
        }
    }
    pub fn play(&mut self, mode: Mode, order: usize, pattern: usize, row: usize) {
        self.apply(&mut Change::Play([
            mode as u16,
            order as u16,
            pattern as u16,
            row as u16,
            0,
        ]));
    }
    pub fn render(&mut self, pcm: &mut [i16], status: &mut Status) {
        // Exactly two signed 16-bit samples per stereo frame.
        unsafe { it_render(pcm.as_mut_ptr(), (pcm.len() / 2) as i32, self.mask, status) }
    }
    /// Events from the last render. Valid until the next one.
    pub fn events(&mut self) -> &[Event] {
        let mut p = std::ptr::null();
        unsafe {
            let n = it_events(&mut p);
            std::slice::from_raw_parts(p, n as usize)
        }
    }
    /// Send `END` and leave notes ringing when the song would repeat.
    pub fn play_once(&mut self) {
        unsafe { it_once() }
        self.play(Mode::Song, 0, 0, 0);
    }
}

// Messages to the worker are a tag, a length and a body.
fn message(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend((parts.iter().map(|p| p.len()).sum::<usize>() as u32).to_ne_bytes());
    for p in parts {
        out.extend(*p)
    }
    out
}
fn receive(input: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    input.read_exact(&mut head)?;
    let len = u32::from_ne_bytes(head[1..].try_into().unwrap()) as usize;
    if len > LIMIT + PCM_LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; len];
    input.read_exact(&mut body)?;
    Ok((head[0], body))
}
fn parse(tag: u8, b: Vec<u8>) -> Option<Change> {
    Some(match tag {
        0 => Change::Mask(u64::from_ne_bytes(b.try_into().ok()?)),
        1 => Change::Play(bytemuck::pod_read_unaligned(b.get(..10)?)),
        2 => {
            let [channel, note, number, volume, sample, glide] = b.try_into().ok()?;
            Change::Note(Note {
                channel,
                note,
                number,
                volume,
                sample: sample != 0,
                glide,
            })
        }
        3 if b.len() == 192 => Change::Header(b),
        4 if b.len() == 256 => Change::Orders(b),
        5 => Change::Macros(b),
        6 if b.len() > 3 && b[0] < 200 => Change::Pattern(b[0], b[1] as u16, b[2..].to_vec()),
        7 if b.len() >= 81 && b[0] < 100 => {
            Change::Sample(b[0], b[1..81].to_vec(), b[81..].to_vec())
        }
        8 if b.len() == 555 && b[0] < 100 => Change::Instrument(b[0], b[1..].to_vec()),
        _ => return None,
    })
}
fn orders(song: &Song) -> [u8; 256] {
    let mut all = [255; 256];
    let n = song.orders.len().min(256);
    all[..n].copy_from_slice(&song.orders[..n]);
    all
}
fn send_pattern(index: usize, rows: &[Row]) -> Vec<u8> {
    message(6, &[&[index as u8, rows.len() as u8], &pack(rows)])
}
fn loan(s: &crate::sample::Sample, instrument: &crate::song::Instrument) -> [Vec<u8>; 2] {
    [
        message(7, &[&[99], &s.head, &s.engine_data()]),
        message(8, &[&[99], &instrument[..]]),
    ]
}
/// Only what differs between two versions of a song.
fn difference(old: &Song, new: &Song) -> Vec<Vec<u8>> {
    let mut out = vec![];
    if old.head != new.head {
        out.push(message(3, &[&new.head]));
    }
    if old.orders != new.orders {
        out.push(message(4, &[&orders(new)]));
    }
    if old.midi != new.midi {
        out.push(message(5, &[&new.midi]));
    }
    for i in 0..old.patterns.len().max(new.patterns.len()) {
        match (old.patterns.get(i), new.patterns.get(i)) {
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => {}
            (_, Some(p)) => out.push(send_pattern(i, p)),
            _ => out.push(send_pattern(i, &[[Default::default(); 64]; 64])),
        }
    }
    let empty = crate::sample::Sample::default();
    for i in 0..old.samples.len().max(new.samples.len()) {
        let (a, b) = (old.samples.get(i), new.samples.get(i).unwrap_or(&empty));
        if a.is_none_or(|a| !Arc::ptr_eq(&a.pcm, &b.pcm)) {
            out.push(message(7, &[&[i as u8], &b.head, &b.engine_data()]));
        } else if a.is_some_and(|a| a.head != b.head) {
            out.push(message(7, &[&[i as u8], &b.head]));
        }
    }
    let blank = crate::song::blank_instrument();
    for i in 0..old.instruments.len().max(new.instruments.len()) {
        let b = new.instruments.get(i).unwrap_or(&blank);
        if old.instruments.get(i).is_none_or(|a| !Arc::ptr_eq(a, b)) {
            out.push(message(8, &[&[i as u8], &b[..]]));
        }
    }
    out
}

// The UI never calls the legacy C loader. A fresh child owns the complete
// lifetime of each replay, including the global state and the audio callback.
pub struct Player {
    child: Child,
    frames: Arc<Mutex<Option<Frame>>>,
    tx: mpsc::Sender<Vec<u8>>,
    last: Instant,
    serial: u16,
    pub mode: Mode,
}
impl Player {
    pub fn open(song: &Song, mask: u64, silent: bool, midi: Option<Arc<Midi>>) -> io::Result<Self> {
        let data = song.save(true).map_err(io::Error::other)?;
        let mut child = Command::new(std::env::current_exe()?)
            .arg(if silent { "--probe-worker" } else { "--worker" })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        // Only the pipe reader and UI share this slot. Never lock on the audio thread.
        // A busy window should always resume at the latest playback position.
        let frames = Arc::new(Mutex::new(None));
        let latest = frames.clone();
        // Use a separate writer so a large file never blocks AppKit.
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let _ = tx.send(message(255, &[&mask.to_ne_bytes(), &data]));
        thread::spawn(move || -> io::Result<()> {
            for next in rx {
                input.write_all(&next)?
            }
            Ok(())
        });
        thread::spawn(move || -> io::Result<()> {
            let mut tag = [0u8; 1];
            let mut f = Frame::zeroed();
            let mut e = Timed::zeroed();
            loop {
                if output.read_exact(&mut tag).is_err() {
                    break;
                }
                if tag[0] == 0 {
                    output.read_exact(bytemuck::bytes_of_mut(&mut f))?;
                    *latest.lock().unwrap() = Some(f);
                } else {
                    output.read_exact(bytemuck::bytes_of_mut(&mut e))?;
                    if let Some(m) = &midi {
                        m.event(&e.event, e.nanos);
                    }
                }
            }
            // The worker is gone, so nothing else will end its notes.
            if let Some(m) = &midi {
                m.silence();
            }
            Ok(())
        });
        Ok(Self {
            child,
            frames,
            last: Instant::now(),
            tx,
            serial: 0,
            mode: Mode::Stop,
        })
    }
    pub fn change(&self, mask: u64) {
        let _ = self.tx.send(message(0, &[&mask.to_ne_bytes()]));
    }
    pub fn play(&mut self, mode: Mode, order: usize, pattern: usize, row: usize) {
        self.mode = mode;
        self.serial = self.serial.wrapping_add(1);
        let v = [
            mode as u16,
            order as u16,
            pattern as u16,
            row as u16,
            self.serial,
        ];
        let _ = self.tx.send(message(1, &[bytemuck::bytes_of(&v)]));
    }
    pub fn note(&self, n: Note) {
        let _ = self.tx.send(message(
            2,
            &[&[
                n.channel,
                n.note,
                n.number,
                n.volume,
                n.sample as u8,
                n.glide,
            ]],
        ));
    }
    /// Hear a sample that is not in the song, through the unused last slot.
    pub fn audition(&self, s: &crate::sample::Sample, channel: u8) {
        let _ = self
            .tx
            .send(message(7, &[&[99], &s.head, &s.engine_data()]));
        self.note(Note {
            channel,
            note: 60,
            number: 100,
            volume: 255,
            sample: true,
            glide: 0,
        });
    }
    /// Put a sound in the unused last slots, to be played as number 100.
    pub fn lend(&self, s: &crate::sample::Sample, instrument: &crate::song::Instrument) {
        for m in loan(s, instrument) {
            let _ = self.tx.send(m);
        }
    }
    pub fn sync(&self, old: &Song, new: &Song) {
        for m in difference(old, new) {
            let _ = self.tx.send(m);
        }
    }
    /// The latest snapshot, ignoring any from before the last play or stop.
    pub fn poll(&mut self) -> Result<Option<Frame>, &'static str> {
        let frame = self.frames.lock().unwrap().take();
        if frame.is_some() {
            self.last = Instant::now();
        }
        if let Ok(Some(code)) = self.child.try_wait() {
            return Err(if code.code() == Some(2) {
                "Could not open the audio output. Check Sound settings."
            } else {
                "Replay failed. Check this file or try another module."
            });
        }
        if self.last.elapsed() > Duration::from_secs(5) {
            return Err("Replay timed out");
        }
        Ok(frame.filter(|f| f.status.serial == self.serial))
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn worker(silent: bool) -> Result<(), Box<dyn std::error::Error>> {
    let (tag, data) = receive(&mut io::stdin())?;
    if tag != 255 || data.len() < 8 {
        return Err("Expected a song".into());
    }
    let mask = u64::from_ne_bytes(data[..8].try_into().unwrap());
    let song = Song::parse(&data[8..], String::new())?;
    drop(data);
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("Missing output device")?;
    let mut config = device.default_output_config()?.config();
    let channels = config.channels as usize;
    if !(8000..=64000).contains(&config.sample_rate.0) {
        config.sample_rate.0 = 48000;
    }
    let rate = config.sample_rate.0;
    let mut engine = match Engine::start(&song, rate, mask) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(3)
        }
    };
    drop(song);
    // Prepare edits here and free what they replace, away from the audio thread.
    let (mut give, mut take) = rtrb::RingBuffer::<Change>::new(4096);
    let (mut discard, mut discarded) = rtrb::RingBuffer::<Change>::new(4096);
    thread::spawn(move || {
        while let Ok((tag, body)) = receive(&mut io::stdin()) {
            let Some(mut change) = parse(tag, body) else {
                continue;
            };
            while let Err(rtrb::PushError::Full(back)) = give.push(change) {
                change = back;
                thread::sleep(Duration::from_millis(1));
            }
        }
        std::process::exit(0)
    });
    let (mut send, mut recv) = rtrb::RingBuffer::new(4);
    let (mut notes, mut noted) = rtrb::RingBuffer::<Timed>::new(4096);
    let mut pcm = [0i16; 4096];
    let mut frame = Frame::zeroed();
    let mut elapsed = 0u64;
    // Sample deadlines avoid accumulating whole-buffer rounding error.
    let interval = u64::from(rate) / 180;
    let mut next = interval;
    let error = Arc::new(AtomicBool::new(false));
    let failed = error.clone();
    let stream = device.build_output_stream(
        &config,
        move |out: &mut [f32], info| {
            const CLOCK_UPTIME_RAW: i32 = 8;
            let stamp = info.timestamp();
            let latency = stamp
                .playback
                .duration_since(&stamp.callback)
                .unwrap_or_default();
            let mut time =
                unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) } + latency.as_nanos() as u64;
            while !discard.is_full()
                && let Ok(mut change) = take.pop()
            {
                engine.apply(&mut change);
                if let Change::Play(_) = change {
                    elapsed = 0;
                    next = interval;
                }
                // There is always room, since only this thread adds to it.
                if let Err(rtrb::PushError::Full(c)) = discard.push(change) {
                    std::mem::forget(c)
                }
            }
            for block in out.chunks_mut(channels * 2048) {
                let count = block.len() / channels;
                engine.render(&mut pcm[..count * 2], &mut frame.status);
                for event in engine.events() {
                    if event.kind != ROW {
                        let nanos =
                            time + u64::from(event.offset) * 1_000_000_000 / u64::from(rate);
                        let _ = notes.push(Timed {
                            nanos,
                            event: *event,
                        });
                    }
                }
                time += count as u64 * 1_000_000_000 / u64::from(rate);
                for (pair, dst) in pcm
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .zip(block.chunks_exact_mut(channels))
                {
                    dst.fill(0.);
                    if !silent {
                        if channels == 1 {
                            dst[0] = (pair[0] as f32 + pair[1] as f32) / 65536.;
                        } else {
                            dst[0] = pair[0] as f32 / 32768.;
                            dst[1] = pair[1] as f32 / 32768.;
                        }
                    }
                }
                elapsed += count as u64;
                if elapsed >= next {
                    frame.seconds = (elapsed / rate as u64) as u32;
                    for i in 0..128 {
                        let j = (i * count / 128) * 2;
                        frame.scope[i] = pcm[j];
                        frame.scope[128 + i] = pcm[j + 1];
                    }
                    let _ = send.push(frame);
                    next = (elapsed / interval + 1) * interval;
                }
            }
        },
        move |_| failed.store(true, Relaxed),
        None,
    )?;
    stream.play()?;
    let mut output = io::stdout().lock();
    while !error.load(Relaxed) {
        while discarded.pop().is_ok() {}
        let mut wrote = false;
        while let Ok(e) = noted.pop() {
            output.write_all(&[1])?;
            output.write_all(bytemuck::bytes_of(&e))?;
            wrote = true;
        }
        if let Ok(mut f) = recv.pop() {
            while let Ok(newer) = recv.pop() {
                f = newer;
            }
            output.write_all(&[0])?;
            output.write_all(bytemuck::bytes_of(&f))?;
            wrote = true;
        }
        if wrote {
            output.flush()?;
        } else {
            thread::sleep(Duration::from_millis(1));
        }
    }
    Err("Audio stream stopped".into())
}

// Headless check of the actual mixer, without opening the output device.
pub fn check(song: Song) -> Result<(), &'static str> {
    if let Some(w) = &song.warning {
        println!("{w}");
    }
    let muted = song.muted();
    let mut engine = Engine::start(&song, 48000, muted)?;
    engine.play(Mode::Song, 0, 0, 0);
    let mut status = Status::zeroed();
    let mut pcm = [0i16; 2048];
    let mut peak = [0u16; 3];
    for (pass, mask) in [muted, u64::MAX, muted].into_iter().enumerate() {
        engine.apply(&mut Change::Mask(mask));
        for j in 0..140 {
            engine.render(&mut pcm, &mut status);
            if j >= 5 {
                peak[pass] = peak[pass].max(pcm.iter().map(|x| x.unsigned_abs()).max().unwrap())
            }
        }
    }
    println!(
        "{} | {} | order {} pattern {} row {} | speed {} tempo {} | peaks {:?}",
        song.file,
        song.title(),
        status.order,
        status.pattern,
        status.row,
        status.speed,
        status.tempo,
        peak
    );
    if peak[0] == 0 || peak[1] != 0 || peak[2] == 0 {
        return Err("Unexpected playback or mute levels");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{Cell, DEMO, blank_instrument, put16};

    fn renders(e: &mut Engine, n: usize) -> (Status, bool, Vec<Event>) {
        let mut state = Status::zeroed();
        let mut pcm = [0i16; 2048];
        let mut heard = false;
        let mut events = vec![];
        for _ in 0..n {
            e.render(&mut pcm, &mut state);
            heard |= pcm.iter().any(|&v| v != 0);
            events.extend(e.events());
        }
        (state, heard, events)
    }
    fn edit(e: &mut Engine, old: &mut Song, change: impl FnOnce(&mut Song)) {
        let mut new = old.clone();
        change(&mut new);
        for m in difference(old, &new) {
            let (tag, body) = receive(&mut &m[..]).unwrap();
            e.apply(&mut parse(tag, body).unwrap());
        }
        *old = new;
    }

    // The only test entering the global C engine in this test process.
    #[test]
    fn engine_plays_edits_previews_and_midi() {
        let mut song = Song::parse(DEMO, "".into()).unwrap();
        let mut e = Engine::start(&song, 48000, 0).unwrap();
        // Idle until asked, then isolate an active channel and restore the mix.
        assert!(!renders(&mut e, 5).1);
        e.play(Mode::Song, 0, 0, 0);
        let (first, heard, events) = renders(&mut e, 1);
        assert!(heard && first.mode == 1);
        assert_eq!(events[0].kind, START);
        let i = first.channel.iter().position(|c| c.volume != 0).unwrap();
        e.mask = !(1u64 << i);
        renders(&mut e, 3);
        let (isolated, audible, _) = renders(&mut e, 1);
        assert!(audible);
        assert!(
            isolated
                .channel
                .iter()
                .enumerate()
                .all(|(j, c)| j == i || c.volume == 0)
        );
        e.mask = u64::MAX;
        renders(&mut e, 3);
        assert!(!renders(&mut e, 1).1);
        e.mask = 0;
        renders(&mut e, 3);
        assert!(renders(&mut e, 1).1);

        // 24 clocks a beat at speed 6 is one per tick, evenly spread.
        e.play(Mode::Song, 0, 0, 0);
        let (_, _, events) = renders(&mut e, 94);
        let clocks = events.iter().filter(|e| e.kind == CLOCK).count();
        assert!((95..=98).contains(&clocks), "{clocks} clocks in 2 s at 120");

        // Pattern loop from a row, with an edit heard while it plays.
        edit(&mut e, &mut song, |s| {
            let p = s.pattern_mut(3);
            p.truncate(8);
        });
        e.play(Mode::Pattern, 0, 3, 5);
        let (s, heard, _) = renders(&mut e, 1);
        assert_eq!((s.mode, s.pattern, s.row, heard), (2, 3, 5, false));
        edit(&mut e, &mut song, |s| {
            s.pattern_mut(3)[2][9] = Cell {
                note: Some(60),
                instrument: 1,
                ..Default::default()
            }
        });
        let (s, heard, events) = renders(&mut e, 60);
        assert!(heard && s.pattern == 3 && s.row < 8);
        assert!(
            events
                .iter()
                .any(|v| v.kind == ON && v.host == 9 && v.note == 60 && v.sample == 1)
        );

        // Editing the audio itself, then silence after stop.
        edit(&mut e, &mut song, |s| s.sample_mut(0).amplify(0));
        renders(&mut e, 2);
        assert!(!renders(&mut e, 60).1);
        song.samples.clear();
        edit(&mut e, &mut song, |s| {
            s.samples = Song::parse(DEMO, "".into()).unwrap().samples
        });
        e.play(Mode::Stop, 0, 0, 0);
        assert!(!renders(&mut e, 20).1);

        // A free note while stopped, in both sample and instrument modes.
        let note = Note {
            channel: 63,
            note: 60,
            number: 1,
            volume: 255,
            sample: true,
            glide: 0,
        };
        e.apply(&mut Change::Note(note));
        let (s, heard, _) = renders(&mut e, 4);
        assert!(heard && s.mode == 0 && s.channel[63].sample == 1);
        e.apply(&mut Change::Note(Note { note: 254, ..note }));
        renders(&mut e, 3);
        assert!(!renders(&mut e, 1).1);
        edit(&mut e, &mut song, |s| {
            let v = s.instrument_mut(1);
            *v = *blank_instrument();
            for i in 0..120 {
                v[0x41 + i * 2] = 1;
            }
            let v = s.instrument_mut(2);
            v[0x3C] = 5;
            v[0x3D] = 40;
            let flags = s.flags() | 4;
            put16(&mut s.head, 44, flags);
        });
        for sample in [true, false] {
            e.apply(&mut Change::Note(Note {
                number: if sample { 1 } else { 2 },
                sample,
                ..note
            }));
            let (s, heard, _) = renders(&mut e, 4);
            assert!(heard, "sample {sample}");
            assert_eq!(s.instruments[63], if sample { 0 } else { 2 });
            e.apply(&mut Change::Note(Note { note: 254, ..note }));
            renders(&mut e, 4);
        }

        // An instrument with a MIDI channel is silent here and heard as events.
        e.apply(&mut Change::Note(Note {
            number: 3,
            sample: false,
            ..note
        }));
        let (_, heard, events) = renders(&mut e, 4);
        let on: Vec<_> = events.iter().filter(|e| e.kind == ON).collect();
        assert!(!heard && on.len() == 1);
        assert_eq!((on[0].midi, on[0].note, on[0].program), (5, 60, 40));
        e.apply(&mut Change::Note(Note {
            note: 255,
            sample: false,
            ..note
        }));
        let (_, _, events) = renders(&mut e, 4);
        assert!(events.iter().any(|e| e.kind == OFF && e.midi == 5));

        // Synthesized sounds, in tune at the edges of each octave's sample.
        let mut patch = crate::patches::preset(2);
        // Leave one oscillator, so that the pitch is clear.
        (patch[35], patch[40]) = (0, 0);
        let listen = |e: &mut Engine, n: usize| -> Vec<f64> {
            let mut state = Status::zeroed();
            let mut pcm = [0i16; 2048];
            let mut out = vec![];
            for _ in 0..n {
                e.render(&mut pcm, &mut state);
                e.events();
                out.extend(pcm.iter().step_by(2).map(|&v| v as f64));
            }
            out
        };
        let loud = |v: &[f64]| v.iter().fold(0f64, |m, x| m.max(x.abs()));
        for (key, sample) in [
            (36, false),
            (41, false),
            (42, false),
            (65, false),
            (66, false),
            (83, false),
            (60, true),
        ] {
            let root = crate::synth::ROOTS[crate::synth::zone(key)];
            let made = crate::synth::sample(&patch, root);
            for m in loan(&made, &crate::synth::trial(&patch, 120)) {
                let (tag, body) = receive(&mut &m[..]).unwrap();
                e.apply(&mut parse(tag, body).unwrap());
            }
            let trial = Note {
                note: key,
                number: 100,
                sample,
                ..note
            };
            e.apply(&mut Change::Note(trial));
            listen(&mut e, 5);
            let v = listen(&mut e, 20);
            let hz = 440. * 2f64.powf((key as f64 - 69.) / 12.);
            let power = |hz: f64| {
                let (mut a, mut b) = (0., 0.);
                for (i, x) in v.iter().enumerate() {
                    let w = (std::f64::consts::PI * i as f64 / v.len() as f64).sin();
                    let t = std::f64::consts::TAU * hz * i as f64 / 48000.;
                    a += x * w * t.cos();
                    b += x * w * t.sin();
                }
                f64::hypot(a, b)
            };
            // Stronger than a sixth of a tone to either side
            let off = 2f64.powf(1. / 36.);
            assert!(loud(&v) > 500., "key {key} is silent");
            assert!(
                power(hz) > power(hz * off) && power(hz) > power(hz / off),
                "key {key} is out of tune"
            );
            // The end that the app sends, then a second for the release
            e.apply(&mut Change::Note(Note {
                note: if sample { 254 } else { 255 },
                ..trial
            }));
            listen(&mut e, 50);
            assert_eq!(loud(&listen(&mut e, 2)), 0., "key {key} goes on");
        }

        // A note played with portamento slides up from the one that sounds,
        // past the end of its octave's sample, and arrives in tune.
        let pitch = |v: &[f64]| -> f64 {
            // The strongest of the semitones around, as a key
            let power = |key: f64| {
                let hz = 440. * 2f64.powf((key - 69.) / 12.);
                let (mut a, mut b) = (0., 0.);
                for (i, x) in v.iter().enumerate() {
                    let w = (std::f64::consts::PI * i as f64 / v.len() as f64).sin();
                    let t = std::f64::consts::TAU * hz * i as f64 / 48000.;
                    a += x * w * t.cos();
                    b += x * w * t.sin();
                }
                f64::hypot(a, b)
            };
            (80..160)
                .map(|half| half as f64 / 2.)
                .map(|key| (key, power(key)))
                .fold((0., 0.), |m, x| if x.1 > m.1 { x } else { m })
                .0
        };
        for sample in [true, false] {
            let made = crate::synth::sample(&patch, 48);
            for m in loan(&made, &crate::synth::trial(&patch, 120)) {
                let (tag, body) = receive(&mut &m[..]).unwrap();
                e.apply(&mut parse(tag, body).unwrap());
            }
            let low = Note {
                note: 48,
                number: 100,
                sample,
                ..note
            };
            e.apply(&mut Change::Note(low));
            listen(&mut e, 5);
            assert_eq!(pitch(&listen(&mut e, 5)), 48.);
            // 19 semitones, a quarter of one each tick: 1.6 s or 74 blocks
            let high = Note {
                note: 67,
                glide: 4,
                ..low
            };
            e.apply(&mut Change::Note(high));
            listen(&mut e, 33);
            let between = pitch(&listen(&mut e, 2));
            assert!((54.0..62.0).contains(&between), "{between}");
            listen(&mut e, 50);
            assert_eq!(pitch(&listen(&mut e, 5)), 67.);
            e.apply(&mut Change::Note(Note { note: 254, ..high }));
            listen(&mut e, 5);
        }
        // The same in a pattern, with the instrument's own sample for each octave
        edit(&mut e, &mut song, |s| {
            s.samples = crate::synth::samples(&patch);
            let slots: Vec<usize> = (0..s.samples.len()).collect();
            let v = s.instrument_mut(0);
            *v = *blank_instrument();
            crate::synth::fill(v, &patch, &slots, 120);
            let p = s.pattern_mut(0);
            *p = vec![[crate::song::Cell::default(); 64]; 64];
            for (row, note) in [(0, 48), (8, 67)] {
                (p[row][0].note, p[row][0].instrument) = (Some(note), 1);
            }
            let all = crate::block::Block::new((0, 0), (63, 0));
            assert_eq!(all.glide(p, 8, 6), 1);
            (s.head[50], s.head[51]) = (6, 120);
        });
        e.play(Mode::Pattern, 0, 0, 0);
        listen(&mut e, 10);
        assert_eq!(pitch(&listen(&mut e, 5)), 48.);
        listen(&mut e, 100);
        assert_eq!(pitch(&listen(&mut e, 5)), 67.);
        e.play(Mode::Stop, 0, 0, 0);

        // An order list without patterns must stop rather than hang.
        edit(&mut e, &mut song, |s| s.orders = vec![254, 254]);
        e.play(Mode::Song, 0, 0, 0);
        assert_eq!(renders(&mut e, 2).0.mode, 0);

        // Exports stop where a song comes round, including by a backward jump.
        edit(&mut e, &mut song, |s| {
            s.orders = vec![0, 4, 0];
            let p = s.pattern_mut(4);
            p.truncate(4);
            (p[1][0].effect, p[1][0].param) = (2, 1);
        });
        e.play_once();
        let (last, _, events) = renders(&mut e, 600);
        assert_eq!(last.mode, 0);
        assert_eq!(events.iter().filter(|e| e.kind == END).count(), 1);
        assert_eq!(events.iter().filter(|e| e.kind == ROW).count(), 66);
    }
}
