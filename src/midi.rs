// The app owns the MIDI port, so Live keeps its connection when a song is
// reloaded. Notes and clock arrive from the audio worker already timestamped.
use crate::player::{CLOCK, Event, OFF, ON, START, STOP};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
};

unsafe extern "C" {
    fn midi_open() -> bool;
    fn midi_listen(on: bool);
    fn midi_send(bytes: *const u8, length: usize, nanos: u64);
}

pub const OUT_OFF: u8 = 0;
pub const OUT_INSTRUMENTS: u8 = 1;
pub const OUT_ALL: u8 = 2;

pub struct Midi {
    pub out: AtomicU8,
    pub clock: AtomicBool,
    /// Sounding notes, so that a stop or a crash never leaves one hanging.
    held: Mutex<Vec<(u8, u8, u8)>>,
    programs: Mutex<[Option<(u8, u16)>; 16]>,
    sink: fn(&[u8], u64),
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
    fn with(sink: fn(&[u8], u64)) -> Self {
        Self {
            out: AtomicU8::new(OUT_OFF),
            clock: AtomicBool::new(false),
            held: Mutex::new(vec![]),
            programs: Mutex::new([None; 16]),
            sink,
        }
    }
    pub fn new() -> Self {
        Self::with(|b, t| unsafe { midi_send(b.as_ptr(), b.len(), t) })
    }
    /// Make the ports visible. They stay for as long as the app is open.
    pub fn open(&self, listen: bool) -> bool {
        unsafe {
            let ok = midi_open();
            midi_listen(ok && listen);
            ok
        }
    }
    pub fn event(&self, e: &Event, nanos: u64) {
        let send = |b: &[u8]| (self.sink)(b, nanos);
        match e.kind {
            CLOCK if self.clock.load(Relaxed) => send(&[0xF8]),
            START if self.clock.load(Relaxed) => send(&[0xFA]),
            STOP if self.clock.load(Relaxed) => send(&[0xFC]),
            ON => {
                let wanted = match self.out.load(Relaxed) {
                    OUT_ALL => true,
                    OUT_INSTRUMENTS => e.midi != 0,
                    _ => false,
                };
                if !wanted {
                    return;
                }
                let channel = if e.midi != 0 { e.midi - 1 } else { e.host } & 15;
                if e.midi != 0 {
                    let mut all = self.programs.lock().unwrap();
                    let program = Some((e.program, e.bank));
                    if all[channel as usize] != program {
                        all[channel as usize] = program;
                        if e.bank != 0xFFFF {
                            send(&[0xB0 | channel, 0, (e.bank >> 7) as u8 & 127]);
                            send(&[0xB0 | channel, 32, e.bank as u8 & 127]);
                        }
                        if e.program < 128 {
                            send(&[0xC0 | channel, e.program]);
                        }
                    }
                }
                self.held.lock().unwrap().push((e.host, channel, e.note));
                send(&[0x90 | channel, e.note, e.velocity]);
            }
            OFF => {
                let channel = if e.midi != 0 { e.midi - 1 } else { e.host } & 15;
                let mut held = self.held.lock().unwrap();
                if let Some(i) = held.iter().position(|&h| h == (e.host, channel, e.note)) {
                    held.swap_remove(i);
                    send(&[0x80 | channel, e.note, 64]);
                }
            }
            _ => {}
        }
    }
    pub fn silence(&self) {
        for (_, channel, note) in self.held.lock().unwrap().drain(..) {
            (self.sink)(&[0x80 | channel, note, 64], 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    static SENT: Mutex<Vec<Vec<u8>>> = Mutex::new(vec![]);

    #[test]
    fn notes_follow_the_routing_and_always_end() {
        let m = Midi::with(|b, _| SENT.lock().unwrap().push(b.to_vec()));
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
