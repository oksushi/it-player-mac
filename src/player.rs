use crate::song::{LIMIT, Song};
use bytemuck::{Pod, Zeroable};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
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
    pub channel: [Channel; 64],
}
const _: () = assert!(size_of::<Status>() == 272);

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
}

// The UI never calls the legacy C loader. A fresh child owns the complete
// lifetime of each replay, including the global state and the audio callback.
pub struct Player {
    child: Child,
    frames: Arc<Mutex<Option<Frame>>>,
    tx: mpsc::Sender<u64>,
    last: Instant,
}
impl Player {
    pub fn play(song: &Song, mask: u64, silent: bool) -> io::Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg(if silent { "--probe-worker" } else { "--worker" })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let data = song.data.clone();
        // Only the pipe reader and UI share this slot. Never lock on the audio thread.
        // A busy window should always resume at the latest playback position.
        let frames = Arc::new(Mutex::new(None));
        let latest = frames.clone();
        // Transfer the very same bytes that were checked and shown by the UI.
        // Use a separate writer so a large file never blocks AppKit.
        let (tx, rx) = mpsc::channel::<u64>();
        thread::spawn(move || -> io::Result<()> {
            input.write_all(&(data.len() as u32).to_ne_bytes())?;
            input.write_all(&mask.to_ne_bytes())?;
            input.write_all(&data)?;
            for next in rx {
                input.write_all(&next.to_ne_bytes())?
            }
            Ok(())
        });
        thread::spawn(move || {
            let mut f = Frame::zeroed();
            while output.read_exact(bytemuck::bytes_of_mut(&mut f)).is_ok() {
                *latest.lock().unwrap() = Some(f);
            }
        });
        Ok(Self {
            child,
            frames,
            last: Instant::now(),
            tx,
        })
    }
    pub fn change(&self, mask: u64) {
        let _ = self.tx.send(mask);
    }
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
        Ok(frame)
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(data: &mut [u8], rate: u32) -> Result<(), &'static str> {
    // Only called once in a dedicated worker, before its stream is built.
    if !unsafe { it_start(data.as_mut_ptr(), data.len() as u32, rate) } {
        return Err("Could not load IT module");
    }
    Ok(())
}

pub fn worker(silent: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut len = [0; 4];
    let mut mask = [0; 8];
    io::stdin().read_exact(&mut len)?;
    io::stdin().read_exact(&mut mask)?;
    let length = u32::from_ne_bytes(len) as usize;
    if length > LIMIT {
        return Err("Module too large".into());
    }
    let mut data = vec![0; length];
    io::stdin().read_exact(&mut data)?;
    let song = Song::parse(data.into(), String::new())?;
    let mut data = song.data.to_vec();
    drop(song);
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("Missing output device")?;
    let mut config = device.default_output_config()?.config();
    let channels = config.channels as usize;
    if !(8000..=64000).contains(&config.sample_rate.0) {
        config.sample_rate.0 = 48000;
    }
    let rate = config.sample_rate.0;
    if let Err(e) = start(&mut data, rate) {
        eprintln!("{e}");
        std::process::exit(3)
    }
    let muted = Arc::new(AtomicU64::new(u64::from_ne_bytes(mask)));
    let commands = muted.clone();
    thread::spawn(move || {
        while io::stdin().read_exact(&mut mask).is_ok() {
            commands.store(u64::from_ne_bytes(mask), Relaxed);
        }
        std::process::exit(0)
    });
    let (mut send, mut recv) = rtrb::RingBuffer::new(4);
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
        move |out: &mut [f32], _| {
            for block in out.chunks_mut(channels * 2048) {
                let count = block.len() / channels;
                // Exactly two signed 16-bit samples per stereo frame.
                unsafe {
                    it_render(
                        pcm.as_mut_ptr(),
                        count as i32,
                        muted.load(Relaxed),
                        &mut frame.status,
                    )
                }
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
        if let Ok(mut f) = recv.pop() {
            while let Ok(newer) = recv.pop() {
                f = newer;
            }
            output.write_all(bytemuck::bytes_of(&f))?;
            output.flush()?;
        } else {
            thread::sleep(Duration::from_millis(2));
        }
    }
    Err("Audio stream stopped".into())
}

// Headless check of the actual mixer, without opening the output device.
pub fn check(song: Song) -> Result<(), &'static str> {
    if let Some(w) = &song.warning {
        println!("{w}");
    }
    let mut data = song.data.to_vec();
    start(&mut data, 48000)?;
    let mut status = Status::zeroed();
    let mut pcm = [0i16; 2048];
    let mut peak = [0u16; 3];
    for (pass, mask) in [song.muted, u64::MAX, song.muted].into_iter().enumerate() {
        for j in 0..140 {
            unsafe { it_render(pcm.as_mut_ptr(), 1024, mask, &mut status) }
            if j >= 5 {
                peak[pass] = peak[pass].max(pcm.iter().map(|x| x.unsigned_abs()).max().unwrap())
            }
        }
    }
    println!(
        "{} | {} | order {} pattern {} row {} | speed {} tempo {} | peaks {:?}",
        song.file,
        song.title,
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
    #[test]
    fn isolate_an_active_channel_and_restore_the_mix() {
        // The only test entering the global C engine in this test process.
        let mut data = crate::song::DEMO.to_vec();
        start(&mut data, 48000).unwrap();
        let mut state = Status::zeroed();
        let mut pcm = [0i16; 2048];
        let mut render = |mask| {
            unsafe { it_render(pcm.as_mut_ptr(), 1024, mask, &mut state) }
            (state, pcm.iter().any(|&v| v != 0))
        };
        let (initial, _) = render(0);
        let i = initial.channel.iter().position(|c| c.volume != 0).unwrap();
        let solo = !(1u64 << i);
        for _ in 0..3 {
            render(solo);
        }
        let (isolated, audible) = render(solo);
        assert!(audible);
        assert!(
            isolated
                .channel
                .iter()
                .enumerate()
                .all(|(j, c)| j == i || c.volume == 0)
        );
        for _ in 0..3 {
            render(u64::MAX);
        }
        assert!(!render(u64::MAX).1);
        for _ in 0..3 {
            render(0);
        }
        assert!(render(0).1);
    }
}
