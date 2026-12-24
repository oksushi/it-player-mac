// The app owns the MIDI port, so Live keeps its connection when a song is
// reloaded. Notes and clock arrive from the audio worker already timestamped.
use crate::player::{BYTES, CLOCK, Event, FILTER, OFF, ON, START, STOP, VOICE};
use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
    },
};

unsafe extern "C" {
    fn midi_open() -> bool;
    fn midi_listen(on: bool);
    fn midi_open_mpe() -> bool;
    fn midi_send(mpe: bool, bytes: *const u8, length: usize, nanos: u64);
}

pub const OUT_OFF: u8 = 0;
pub const OUT_INSTRUMENTS: u8 = 1;
pub const OUT_ALL: u8 = 2;
/// Routing, clock, keyboard in, follow transport, bend range, volume, pan and
/// filter, macros, MPE. Most synthesizers bend by 2 semitones until told otherwise.
pub const DEFAULTS: [u8; 9] = [OUT_OFF, 0, 0, 0, 2, 1, 1, 1, 0];
/// Send every note by MPE, rather than those of one MIDI channel.
pub const MPE_ALL: u8 = 17;

pub struct Midi {
    pub out: AtomicU8,
    pub clock: AtomicBool,
    /// Semitones that a full bend moves the receiver, or 0 to send no bends
    pub bend: AtomicU8,
    /// The controller that carries volume, or 0
    pub volume: AtomicU8,
    pub pan: AtomicBool,
    pub macros: AtomicBool,
    /// The MIDI channel whose notes go to the MPE port, 0 or `MPE_ALL`
    pub mpe: AtomicU8,
    state: Mutex<State>,
    sink: fn(bool, &[u8], u64),
}
#[derive(Default)]
struct State {
    /// Sounding notes, so that a stop or a crash never leaves one hanging.
    held: Vec<Held>,
    /// Notes that a macro started, by port and channel
    loose: Vec<(bool, u8, u8)>,
    channels: [Channel; 16],
    /// The MPE port. The first channel speaks for all of them.
    zone: [Channel; 16],
    /// Whether the receiver has been told about the zone
    zoned: bool,
    /// Counts notes, to find the member channel that has rested the longest.
    now: u32,
    /// The filter that a song set for each of its channels
    cutoff: BTreeMap<u8, u8>,
    /// A macro that has not all arrived
    bytes: Vec<u8>,
    status: u8,
}
struct Held {
    key: Key,
    mpe: bool,
    channel: u8,
    /// Differs from the note once a slide has gone past the bend range.
    played: u8,
    velocity: u8,
}
/// Tracker channel, MIDI channel, note and voice
type Key = (u8, u8, u8, u16);
/// What a MIDI channel was last told. Bends and controllers move everything on
/// a channel, so they follow its newest note.
#[derive(Clone, Copy, Default)]
struct Channel {
    program: Option<(u8, u16)>,
    newest: Option<Key>,
    used: u32,
    shift: i16,
    strike: u8,
    range: u8,
    bend: Option<u16>,
    level: Option<u8>,
    pan: Option<u8>,
    timbre: Option<u8>,
}
const CENTRE: u16 = 8192;
const PAN: u8 = 10;
const RESONANCE: u8 = 71;
const CUTOFF: u8 = 74;
/// In place of a controller number: MPE has the pressure of each note, while
/// volume and expression are for the whole zone.
const PRESSURE: u8 = 255;
/// The bend range that MPE receivers start with
const MPE_RANGE: u8 = 48;

impl Channel {
    fn bend(&mut self, n: u8, value: u16, send: &impl Fn(&[u8])) {
        if self.bend.replace(value) != Some(value) {
            send(&[0xE0 | n, value as u8 & 127, (value >> 7) as u8]);
        }
    }
    fn level(&mut self, n: u8, volume: u8, value: u8, send: &impl Fn(&[u8])) {
        if self.level.replace(value) == Some(value) {
        } else if volume == PRESSURE {
            send(&[0xD0 | n, value]);
        } else {
            send(&[0xB0 | n, volume, value]);
        }
    }
    fn timbre(&mut self, n: u8, value: u8, send: &impl Fn(&[u8])) {
        if self.timbre.replace(value) != Some(value) {
            send(&[0xB0 | n, CUTOFF, value]);
        }
    }
    /// A macro changed one of these, so the next note has to set it again.
    fn forget(&mut self, m: &[u8]) {
        match m[0] & 0xF0 {
            0xB0 => (self.level, self.pan) = (None, None),
            0xC0 => self.program = None,
            0xD0 => self.level = None,
            0xE0 => self.bend = None,
            _ => {}
        }
    }
    /// Back to a plain sound, for whatever plays this channel next.
    fn rest(&mut self, n: u8, volume: u8, send: &impl Fn(&[u8])) {
        if self.bend.is_some_and(|v| v != CENTRE) {
            self.bend(n, CENTRE, send);
        }
        if volume != 0 && self.level.is_some() {
            self.level(n, volume, if volume == PRESSURE { 0 } else { 127 }, send);
        }
        if self.timbre.is_some() {
            self.timbre(n, 127, send);
        }
        if self.pan.is_some_and(|v| v != 64) {
            send(&[0xB0 | n, PAN, 64]);
        }
        (self.level, self.pan, self.newest) = (None, None, None);
        self.timbre = None;
        (self.shift, self.strike) = (0, 0);
        self.range = 0;
    }
}
/// The complete channel and exclusive messages in a macro. A message without a
/// status byte repeats the last one. Clock and transport stay with the tracker.
fn messages(mut b: &[u8], status: &mut u8) -> Vec<Vec<u8>> {
    let mut out = vec![];
    while let Some(&first) = b.first() {
        if first == 0xF0 {
            let end = b[1..]
                .iter()
                .position(|&v| v > 127)
                .map_or(b.len(), |i| i + 1);
            let mut m = b[..end].to_vec();
            m.push(0xF7);
            out.push(m);
            b = &b[(end + usize::from(b.get(end) == Some(&0xF7))).min(b.len())..];
            continue;
        }
        if first > 127 {
            *status = if first < 0xF0 { first } else { 0 };
            b = &b[1..];
            // A program change and a pressure have one value, but never none.
            if b.first().is_none_or(|&v| v > 127) {
                continue;
            }
        }
        let len = if matches!(*status, 0xC0..=0xDF) { 1 } else { 2 };
        match b.get(..len) {
            Some(data) if *status != 0 && data.iter().all(|&v| v < 128) => {
                out.push([&[*status], data].concat());
                b = &b[len..];
            }
            _ => b = &b[1..],
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    On(u8, u8),
    Off(u8),
    Start,
    Stop,
}
static QUEUE: Mutex<Vec<Input>> = Mutex::new(vec![]);

fn decode(mut b: &[u8]) -> Vec<Input> {
    let mut out = vec![];
    while let Some(&status) = b.first() {
        let len = match status {
            0xF8..=0xFF => 1,
            0xF1 | 0xF3 => 2,
            0xF2 => 3,
            0xC0..=0xDF => 2,
            0x80..=0xEF => 3,
            // System exclusive, or data without a status byte
            _ => {
                b = &b[1..];
                continue;
            }
        };
        let Some(m) = b.get(..len) else { break };
        match status {
            0x90..=0x9F if m[2] > 0 => out.push(Input::On(m[1] & 127, m[2] & 127)),
            0x80..=0x9F => out.push(Input::Off(m[1] & 127)),
            0xFA | 0xFB => out.push(Input::Start),
            0xFC => out.push(Input::Stop),
            _ => {}
        }
        b = &b[len..];
    }
    out
}

#[unsafe(no_mangle)]
extern "C" fn tracker_midi_in(bytes: *const u8, length: usize) {
    // CoreMIDI calls this on its own thread.
    let found = decode(unsafe { std::slice::from_raw_parts(bytes, length) });
    if !found.is_empty()
        && let Ok(mut q) = QUEUE.lock()
        && q.len() < 1024
    {
        q.extend(found);
    }
}
pub fn received() -> Vec<Input> {
    std::mem::take(&mut QUEUE.lock().unwrap())
}

impl Midi {
    fn with(sink: fn(bool, &[u8], u64)) -> Self {
        Self {
            out: AtomicU8::new(OUT_OFF),
            clock: AtomicBool::new(false),
            bend: AtomicU8::new(0),
            volume: AtomicU8::new(0),
            pan: AtomicBool::new(false),
            macros: AtomicBool::new(false),
            mpe: AtomicU8::new(0),
            state: Default::default(),
            sink,
        }
    }
    pub fn new() -> Self {
        Self::with(|mpe, b, t| unsafe { midi_send(mpe, b.as_ptr(), b.len(), t) })
    }
    /// Make the ports visible. They stay for as long as the app is open.
    pub fn open(&self, listen: bool) -> bool {
        unsafe {
            let ok = midi_open();
            midi_listen(ok && listen);
            ok
        }
    }
    /// Make the MPE port visible as well.
    pub fn open_mpe(&self) -> bool {
        unsafe { midi_open_mpe() }
    }
    pub fn event(&self, e: &Event, nanos: u64) {
        let state = &mut *self.state.lock().unwrap();
        let n = if e.midi != 0 { e.midi - 1 } else { e.host } & 15;
        let voice = if e.kind == ON { e.row } else { e.bank };
        let key = (e.host, e.midi, e.note, voice);
        if e.kind == OFF {
            // Even when the routing changed since the note began
            if let Some(i) = state.held.iter().position(|h| h.key == key) {
                let h = state.held.swap_remove(i);
                (self.sink)(h.mpe, &[0x80 | h.channel, h.played, 64], nanos);
                let all = if h.mpe {
                    &mut state.zone
                } else {
                    &mut state.channels
                };
                let c = &mut all[h.channel as usize];
                state.now += 1;
                c.used = state.now;
                if c.newest == Some(key) {
                    c.newest = None;
                }
            }
            return;
        }
        if matches!(e.kind, CLOCK | START | STOP) {
            if e.kind != CLOCK {
                self.rest(state, nanos);
            }
            if self.clock.load(Relaxed) {
                let b = match e.kind {
                    CLOCK => 0xF8,
                    START => 0xFA,
                    _ => 0xFC,
                };
                (self.sink)(false, &[b], nanos);
            }
            return;
        }
        let wanted = match self.out.load(Relaxed) {
            OUT_ALL => true,
            OUT_INSTRUMENTS => e.midi != 0,
            _ => false,
        };
        if !wanted {
            return;
        }
        let mpe = match self.mpe.load(Relaxed) {
            0 => false,
            MPE_ALL => true,
            v => v == n + 1,
        };
        let send = |b: &[u8]| (self.sink)(mpe, b, nanos);
        if e.kind == BYTES {
            return self.bytes(state, e, n, mpe, nanos);
        }
        if e.kind == FILTER {
            if !self.pan.load(Relaxed) {
                return;
            }
            let value = e.velocity & 127;
            if !mpe {
                let k = if e.note == 0 { CUTOFF } else { RESONANCE };
                send(&[0xB0 | n, k, value]);
            } else if e.note == 0 {
                // The third dimension of MPE, for this channel's notes only
                state.cutoff.insert(e.host, value);
                for (n, c) in (0..).zip(&mut state.zone) {
                    if c.newest.is_some_and(|k| k.0 == e.host) {
                        c.timbre(n, value, &send);
                    }
                }
            }
            return;
        }
        let new = e.kind == VOICE && e.instrument != 0;
        // MPE gives each note a channel of its own while there are enough.
        let n = if !mpe {
            n
        } else if new {
            if !state.zoned {
                state.zoned = true;
                // Registered parameter 6 on the first channel makes a zone.
                for (k, v) in [(101, 0), (100, 6), (6, 15), (101, 127), (100, 127)] {
                    send(&[0xB0, k, v]);
                }
            }
            let held = |n: u8| {
                state
                    .held
                    .iter()
                    .filter(|h| h.mpe && h.channel == n)
                    .count()
            };
            (1..16)
                .min_by_key(|&n| (held(n), state.zone[n as usize].used))
                .unwrap()
        } else {
            match state.zone.iter().position(|c| c.newest == Some(key)) {
                Some(n) => n as u8,
                None => return,
            }
        };
        let c = if mpe {
            &mut state.zone[n as usize]
        } else {
            &mut state.channels[n as usize]
        };
        match e.kind {
            ON => {
                let program = Some((e.program, e.bank));
                let velocity = match c.strike {
                    0 => e.velocity,
                    v => v,
                };
                let played = (e.note as i16 + c.shift).clamp(0, 127) as u8;
                let on = [0x90 | n, played, velocity];
                // A sound is for the whole zone.
                let (c, n) = if mpe { (&mut state.zone[0], 0) } else { (c, n) };
                if e.midi != 0 && c.program != program {
                    c.program = program;
                    if e.bank != 0xFFFF {
                        send(&[0xB0 | n, 0, (e.bank >> 7) as u8 & 127]);
                        send(&[0xB0 | n, 32, e.bank as u8 & 127]);
                    }
                    if e.program < 128 {
                        send(&[0xC0 | n, e.program]);
                    }
                }
                state.held.push(Held {
                    key,
                    mpe,
                    channel: on[0] & 15,
                    played,
                    velocity,
                });
                send(&on);
            }
            VOICE => {
                if new {
                    state.now += 1;
                    c.used = state.now;
                    c.newest = Some(key);
                    (c.shift, c.strike) = (0, 0);
                } else if c.newest != Some(key) {
                    return;
                }
                let volume = self.level(mpe);
                if volume != 0 {
                    if new {
                        c.strike = e.program;
                    }
                    c.level(n, volume, e.velocity, &send);
                }
                let cutoff = state.cutoff.get(&e.host).copied();
                if mpe && new && (cutoff.is_some() || c.timbre.is_some()) {
                    c.timbre(n, cutoff.unwrap_or(127), &send);
                }
                if !mpe && self.pan.load(Relaxed) && c.pan.replace(e.sample) != Some(e.sample) {
                    send(&[0xB0 | n, PAN, e.sample]);
                }
                let range = if mpe {
                    MPE_RANGE
                } else {
                    self.bend.load(Relaxed)
                };
                if range == 0 {
                    return;
                }
                if c.range != range {
                    c.range = range;
                    // Registered parameter 0 is the bend range.
                    for (k, v) in [
                        (101, 0),
                        (100, 0),
                        (6, range),
                        (38, 0),
                        (101, 127),
                        (100, 127),
                    ] {
                        send(&[0xB0 | n, k, v]);
                    }
                }
                let pitch = f32::from(e.row as i16) / 256.;
                let before = c.shift;
                if (pitch - f32::from(c.shift)).abs() > f32::from(range) {
                    c.shift = pitch.round() as i16;
                }
                let part = (pitch - f32::from(c.shift)) / f32::from(range);
                let value = (8192. + part * 8192.).round().clamp(0., 16383.) as u16;
                c.bend(n, value, &send);
                if new || c.shift == before {
                    return;
                }
                // Past the range, so carry on from a nearer note. They overlap,
                // which a synthesizer that plays legato does not hear as a gap.
                if let Some(h) = state.held.iter_mut().find(|h| h.key == key) {
                    let next = (e.note as i16 + c.shift).clamp(0, 127) as u8;
                    if next != h.played {
                        send(&[0x90 | n, next, h.velocity]);
                        send(&[0x80 | n, h.played, 64]);
                        h.played = next;
                    }
                }
            }
            _ => {}
        }
    }
    /// What carries the level of a note
    fn level(&self, mpe: bool) -> u8 {
        match self.volume.load(Relaxed) {
            0 => 0,
            _ if mpe => PRESSURE,
            v => v,
        }
    }
    fn bytes(&self, state: &mut State, e: &Event, n: u8, mpe: bool, nanos: u64) {
        if !self.macros.load(Relaxed) {
            return;
        }
        let part = &bytemuck::bytes_of(e)[8..];
        let count = (e.note & 127) as usize;
        state.bytes.extend(&part[..count.min(8)]);
        if e.note & 128 != 0 {
            return;
        }
        for mut m in messages(&std::mem::take(&mut state.bytes), &mut state.status) {
            // A macro can also name a channel that is not the note's own.
            let mpe = mpe && (m[0] == 0xF0 || m[0] & 15 == n);
            let send = |b: &[u8]| (self.sink)(mpe, b, nanos);
            if m[0] == 0xF0 {
                send(&m);
                continue;
            }
            if mpe {
                // Pressure, bend and timbre belong to notes, and the rest to
                // the zone. MPE has no other kind of pressure on one note.
                if m[0] & 0xF0 == 0xA0 {
                    m = vec![0xD0, m[2]];
                }
                let kind = m[0] & 0xF0;
                if matches!(kind, 0xD0 | 0xE0) || kind == 0xB0 && m[1] == CUTOFF {
                    for (n, c) in (0..).zip(&mut state.zone) {
                        if c.newest.is_some_and(|k| k.0 == e.host) {
                            m[0] = kind | n;
                            send(&m);
                            c.forget(&m);
                        }
                    }
                    continue;
                }
                m[0] = kind;
            }
            send(&m);
            let to = m[0] & 15;
            match m[0] & 0xF0 {
                0x90 if m[2] > 0 => state.loose.push((mpe, to, m[1])),
                0x80 | 0x90 => state.loose.retain(|&v| v != (mpe, to, m[1])),
                _ => {}
            }
            let all = if mpe {
                &mut state.zone
            } else {
                &mut state.channels
            };
            all[to as usize].forget(&m);
        }
    }
    fn rest(&self, state: &mut State, nanos: u64) {
        for (mpe, n, note) in state.loose.drain(..) {
            (self.sink)(mpe, &[0x80 | n, note, 64], nanos);
        }
        for (mpe, all) in [(false, &mut state.channels), (true, &mut state.zone)] {
            let volume = self.level(mpe);
            for (n, c) in (0..).zip(all) {
                c.rest(n, volume, &|b: &[u8]| (self.sink)(mpe, b, nanos));
            }
        }
        state.zoned = false;
        state.cutoff.clear();
        state.bytes.clear();
    }
    /// End everything that sounds and put the receivers' controllers back.
    pub fn silence(&self) {
        let state = &mut *self.state.lock().unwrap();
        for h in state.held.drain(..) {
            (self.sink)(h.mpe, &[0x80 | h.channel, h.played, 64], 0);
        }
        self.rest(state, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    static SENT: Mutex<Vec<Vec<u8>>> = Mutex::new(vec![]);

    #[test]
    fn notes_follow_the_routing_and_always_end() {
        let m = Midi::with(|_, b, _| SENT.lock().unwrap().push(b.to_vec()));
        let e = Event {
            kind: ON,
            host: 17,
            note: 60,
            velocity: 100,
            ..Event::zeroed()
        };
        m.event(&e, 0);
        m.out.store(OUT_INSTRUMENTS, Relaxed);
        m.event(&e, 0);
        let clock = Event { kind: CLOCK, ..e };
        m.event(&clock, 0);
        assert!(SENT.lock().unwrap().is_empty());
        let routed = Event {
            midi: 3,
            program: 7,
            bank: 0xFFFF,
            ..e
        };
        m.event(&routed, 0);
        m.out.store(OUT_ALL, Relaxed);
        m.event(&e, 0);
        // Changing the routing must not swallow the matching note-off.
        m.out.store(OUT_OFF, Relaxed);
        m.event(
            &Event {
                kind: OFF,
                ..routed
            },
            0,
        );
        m.silence();
        m.clock.store(true, Relaxed);
        m.event(&clock, 0);
        assert_eq!(
            *SENT.lock().unwrap(),
            [
                vec![0xC2, 7],
                vec![0x92, 60, 100],
                vec![0x91, 60, 100],
                vec![0x82, 60, 64],
                vec![0x81, 60, 64],
                vec![0xF8]
            ]
        );
    }
    static BENT: Mutex<Vec<Vec<u8>>> = Mutex::new(vec![]);
    #[test]
    fn slides_volume_and_macros_become_messages() {
        let m = Midi::with(|_, b, _| BENT.lock().unwrap().push(b.to_vec()));
        let sent = || std::mem::take(&mut *BENT.lock().unwrap());
        m.out.store(OUT_ALL, Relaxed);
        m.bend.store(2, Relaxed);
        m.volume.store(11, Relaxed);
        m.pan.store(true, Relaxed);
        m.macros.store(true, Relaxed);
        let voice = |new: u8, semitones: f32, level: u8| Event {
            kind: VOICE,
            note: 48,
            velocity: level,
            sample: 64,
            instrument: new,
            program: 90,
            row: (semitones * 256.) as i16 as u16,
            ..Event::zeroed()
        };
        let on = Event {
            kind: ON,
            note: 48,
            velocity: 1,
            ..Event::zeroed()
        };
        // A fade-in strikes at full strength, with everything set beforehand.
        m.event(&voice(1, 0., 0), 0);
        m.event(&on, 0);
        let first = sent();
        assert_eq!(first[0], [0xB0, 11, 0]);
        assert_eq!(first[1], [0xB0, 10, 64]);
        assert!(first.contains(&vec![0xB0, 6, 2]), "no bend range");
        assert_eq!(
            first[first.len() - 2..],
            [vec![0xE0, 0, 64], vec![0x90, 48, 90]]
        );
        // Only what changed is sent. Half the range is half the bend.
        m.event(&voice(0, 1., 0), 0);
        m.event(&voice(0, 1., 70), 0);
        m.event(&voice(0, -2., 70), 0);
        m.event(&voice(0, 2., 70), 0);
        assert_eq!(
            sent(),
            [
                vec![0xE0, 0, 96],
                vec![0xB0, 11, 70],
                vec![0xE0, 0, 0],
                vec![0xE0, 127, 127]
            ]
        );
        // Past the range it moves on to a nearer note, and ends that one.
        m.event(&voice(0, 3., 70), 0);
        m.event(&voice(0, 4., 70), 0);
        m.event(&Event { kind: OFF, ..on }, 0);
        assert_eq!(
            sent(),
            [
                vec![0xE0, 0, 64],
                vec![0x90, 51, 90],
                vec![0x80, 48, 64],
                vec![0xE0, 0, 96],
                vec![0x80, 51, 64]
            ]
        );
        // An older note on the channel leaves the newest one's bend alone.
        m.event(
            &Event {
                note: 40,
                ..voice(0, 1., 9)
            },
            0,
        );
        assert!(sent().is_empty());
        // Stopping puts the channel back.
        m.event(&Event { kind: STOP, ..on }, 0);
        assert_eq!(sent(), [vec![0xE0, 0, 64], vec![0xB0, 11, 127]]);

        let bytes = |b: &[u8], more: u8| {
            let mut e = Event {
                kind: BYTES,
                note: b.len() as u8 | more,
                ..Event::zeroed()
            };
            bytemuck::bytes_of_mut(&mut e)[8..8 + b.len()].copy_from_slice(b);
            e
        };
        // An exclusive message in two parts, then a note that a stop has to end.
        m.event(&bytes(&[0xF0, 1, 2, 3, 4, 5, 6, 7], 128), 0);
        m.event(&bytes(&[8, 0xF7, 0x93, 60, 99], 0), 0);
        assert_eq!(
            sent(),
            [vec![0xF0, 1, 2, 3, 4, 5, 6, 7, 8, 0xF7], vec![0x93, 60, 99]]
        );
        m.silence();
        assert_eq!(sent(), [[0x83, 60, 64]]);
        m.macros.store(false, Relaxed);
        m.event(&bytes(&[0xB0, 1, 2], 0), 0);
        assert!(sent().is_empty());
    }
    static SPREAD: Mutex<Vec<(bool, Vec<u8>)>> = Mutex::new(vec![]);
    #[test]
    fn mpe_gives_each_note_its_own_bend() {
        let m = Midi::with(|mpe, b, _| SPREAD.lock().unwrap().push((mpe, b.to_vec())));
        let sent = || std::mem::take(&mut *SPREAD.lock().unwrap());
        // Without the registered parameters that set up a channel
        let plain = || -> Vec<Vec<u8>> {
            let setup = |b: &[u8]| b[0] & 0xF0 == 0xB0 && matches!(b[1], 6 | 38 | 100 | 101);
            let all = sent();
            assert!(all.iter().all(|v| v.0), "on the wrong port: {all:?}");
            all.into_iter().map(|v| v.1).filter(|b| !setup(b)).collect()
        };
        m.out.store(OUT_INSTRUMENTS, Relaxed);
        m.bend.store(2, Relaxed);
        m.volume.store(11, Relaxed);
        m.pan.store(true, Relaxed);
        m.macros.store(true, Relaxed);
        m.mpe.store(3, Relaxed);
        let base = |host: u8, note: u8| Event {
            host,
            note,
            midi: 3,
            ..Event::zeroed()
        };
        let at = |host: u8, note: u8, semitones: f32, level: u8| Event {
            kind: VOICE,
            velocity: level,
            sample: 20,
            bank: host as u16,
            row: (semitones * 256.) as i16 as u16,
            ..base(host, note)
        };
        let press = |host: u8, note: u8| {
            let start = at(host, note, 0., 127);
            m.event(
                &Event {
                    instrument: 1,
                    program: 100,
                    ..start
                },
                0,
            );
            let on = Event {
                kind: ON,
                velocity: 100,
                program: 255,
                bank: 0xFFFF,
                row: host as u16,
                ..base(host, note)
            };
            m.event(&on, 0);
        };
        let lift = |host: u8, note: u8| {
            m.event(
                &Event {
                    kind: OFF,
                    bank: host as u16,
                    ..base(host, note)
                },
                0,
            );
        };
        press(0, 60);
        let first = sent();
        // The zone of 15 channels, then a bend range of 48 on the first of them
        assert_eq!(
            first[..3],
            [
                (true, vec![0xB0, 101, 0]),
                (true, vec![0xB0, 100, 6]),
                (true, vec![0xB0, 6, 15])
            ]
        );
        assert!(first.contains(&(true, vec![0xB1, 6, 48])));
        assert_eq!(first.last().unwrap(), &(true, vec![0x91, 60, 100]));
        press(1, 64);
        assert_eq!(
            plain(),
            [vec![0xD2, 127], vec![0xE2, 0, 64], vec![0x92, 64, 100]]
        );
        // The older note of a chord moves alone, two octaves without a new note.
        m.event(&at(0, 60, 24., 127), 0);
        m.event(&at(1, 64, 0., 50), 0);
        assert_eq!(plain(), [vec![0xE1, 0, 96], vec![0xD2, 50]]);
        // The filter reaches its own tracker channel, now and for later notes.
        let filter = Event {
            kind: FILTER,
            note: 0,
            velocity: 40,
            ..base(1, 0)
        };
        m.event(&filter, 0);
        assert_eq!(plain(), [[0xB2, 74, 40]]);
        lift(1, 64);
        press(1, 64);
        let again = plain();
        assert_eq!(again[0], [0x82, 64, 64]);
        // The channel that rested the longest, so that a release is not bent
        assert!(again.contains(&vec![0xB3, 74, 40]), "{again:?}");
        assert_eq!(again.last().unwrap(), &[0x93, 64, 100]);
        // Macros: the wheel is for the zone, and pressure for the note.
        let bytes = |b: [u8; 3]| Event {
            kind: BYTES,
            velocity: b[0],
            sample: b[1],
            instrument: b[2],
            ..base(1, 3)
        };
        m.event(&bytes([0xB2, 1, 9]), 0);
        m.event(&bytes([0xA2, 64, 8]), 0);
        assert_eq!(plain(), [vec![0xB0, 1, 9], vec![0xD3, 8]]);
        // Another channel is not part of this, nor is its macro.
        m.event(&bytes([0xB6, 1, 9]), 0);
        let other = Event {
            kind: ON,
            midi: 5,
            velocity: 9,
            program: 255,
            bank: 0xFFFF,
            ..base(9, 50)
        };
        m.event(&other, 0);
        assert_eq!(
            sent(),
            [(false, vec![0xB6, 1, 9]), (false, vec![0x94, 50, 9])]
        );
        m.event(
            &Event {
                kind: OFF,
                bank: 0,
                ..other
            },
            0,
        );
        // More notes than channels still all sound and all end.
        for host in 2..22 {
            press(host, 70);
        }
        m.silence();
        let all = sent();
        for n in 1..16 {
            let count = |kind: u8| all.iter().filter(|v| v.0 && v.1[0] == kind | n).count();
            let before = usize::from(n == 1 || n == 3);
            assert!(count(0x90) >= 1 - before, "channel {n} is unused");
            assert_eq!(count(0x80), count(0x90) + before, "channel {n}");
        }
        assert!(all.contains(&(true, vec![0xE1, 0, 64])));
    }
    #[test]
    fn macros_are_split_into_whole_messages() {
        let split = |b: &[u8]| messages(b, &mut 0);
        assert_eq!(
            split(&[0xB2, 1, 64, 2, 65, 0xD2, 9]),
            [vec![0xB2, 1, 64], vec![0xB2, 2, 65], vec![0xD2, 9]]
        );
        // Without its end, cut short, without a status, and the transport
        assert_eq!(split(&[0xF0, 1]), [[0xF0, 1, 0xF7]]);
        for b in [
            &[0xB0, 1][..],
            &[1, 2],
            &[0xFA],
            &[0xFF],
            &[0xF8, 5, 5],
            &[0x90],
        ] {
            assert!(split(b).is_empty(), "{b:?}");
        }
        assert_eq!(split(&[0x90, 0xB0, 1, 2]), [[0xB0, 1, 2]]);
    }
    #[test]
    fn input_ignores_clock_and_treats_zero_velocity_as_off() {
        assert_eq!(
            decode(&[
                0xF8, 0x90, 60, 90, 0x91, 60, 0, 0xB0, 1, 2, 0xFA, 0xFC, 0x90, 1
            ]),
            [Input::On(60, 90), Input::Off(60), Input::Start, Input::Stop]
        );
    }
}
