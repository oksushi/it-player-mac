mod app;
mod block;
mod browser;
mod chop;
mod export;
mod fields;
mod help;
mod input;
mod lists;
mod midi;
mod motion;
mod patches;
mod pattern;
mod player;
mod sample;
mod sandbox;
mod screen;
mod song;
mod synth;
mod synth_screen;
#[cfg(test)]
mod tests;
mod views;
mod voices;
use song::Song;
use std::{
    ffi::{CStr, OsStr, c_char, c_void},
    os::unix::ffi::OsStrExt,
    path::Path,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let arg = args.next();
    let mode = arg.as_deref().and_then(|x| x.to_str());
    match mode {
        Some("--worker" | "--probe-worker") => {
            if let Err(e) = player::worker(mode == Some("--probe-worker")) {
                eprintln!("{e}");
                std::process::exit(2)
            }
        }
        // One song on stdin becomes a WAV file, with its events on stdout.
        Some("--render") => {
            let mask = args.next().ok_or("Missing channel mask")?;
            let file = args.next().ok_or("Missing file")?;
            export::worker(&mask.to_string_lossy(), Path::new(&file))?
        }
        Some("--export-live") => {
            let song = Song::read(Path::new(&args.next().ok_or("Missing file")?))?;
            let folder = args.next().ok_or("Missing folder")?;
            let (say, news) = std::sync::mpsc::channel();
            let made = export::ableton(&song, song.muted(), Path::new(&folder), &say)?;
            drop(news);
            println!("{}", made.display());
        }
        Some("--check" | "--probe") => {
            let song = Song::read(Path::new(&args.next().ok_or("Missing file")?))?;
            if mode == Some("--check") {
                sandbox::enter()?;
                player::check(song)?
            } else {
                let mut p = player::Player::open(&song, song.muted(), true, None)?;
                p.play(player::Mode::Song, 0, 0, 0);
                loop {
                    if let Some(f) = p.poll()? {
                        if f.seconds >= 10 {
                            return Err("No signal within ten seconds".into());
                        }
                        if f.seconds > 0 && f.scope.iter().any(|&v| v != 0) {
                            println!("Core Audio OK at row {}", f.status.row);
                            break;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
        }
        _ => {
            let mut window = Window {
                app: app::App::new(),
                screen: screen::Screen::new(),
            };
            if let Some(path) = arg
                .map(std::path::PathBuf::from)
                .filter(|p| p.exists())
                .or_else(app::last)
            {
                window.app.load(path);
            }
            window.app.connect();
            unsafe { run_window(std::ptr::from_mut(&mut window).cast()) }
        }
    }
    Ok(())
}

struct Window {
    app: app::App,
    screen: screen::Screen,
}
unsafe extern "C" {
    fn run_window(window: *mut c_void);
}
fn path(file: *const c_char) -> std::path::PathBuf {
    // AppKit always passes a valid, terminated path.
    OsStr::from_bytes(unsafe { CStr::from_ptr(file) }.to_bytes()).into()
}
/// Copy text into a buffer that AppKit owns.
fn give(bytes: &[u8], text: *mut c_char, size: usize) -> bool {
    if bytes.len() >= size || bytes.contains(&0) {
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), text.cast(), bytes.len());
        *text.add(bytes.len()) = 0;
    }
    true
}
// AppKit makes these callbacks serially on the main thread during run_window.
#[unsafe(no_mangle)]
extern "C" fn tracker_tick(w: &mut Window, timestamp: f64) -> bool {
    w.app.tick(timestamp);
    std::mem::take(&mut w.app.dirty)
}
#[unsafe(no_mangle)]
extern "C" fn tracker_pixels(w: &mut Window) -> *const u32 {
    w.screen.draw(&w.app);
    w.screen.0.as_ptr()
}
#[unsafe(no_mangle)]
extern "C" fn tracker_key(w: &mut Window, code: u16, ch: u8, mods: u8, repeat: bool) {
    w.app.press_key(input::Key {
        code,
        ch,
        mods,
        repeat,
    })
}
#[unsafe(no_mangle)]
extern "C" fn tracker_key_up(w: &mut Window, code: u16) {
    w.app.key_up(code)
}
#[unsafe(no_mangle)]
extern "C" fn tracker_click(w: &mut Window, x: u32, y: u32, double: bool) {
    w.app.click(x as usize, y as usize, double)
}
#[unsafe(no_mangle)]
extern "C" fn tracker_drag(w: &mut Window, x: u32, y: u32) {
    w.app.drag(x as usize, y as usize)
}
#[unsafe(no_mangle)]
extern "C" fn tracker_command(w: &mut Window, id: i32) {
    w.app.command(id)
}
#[unsafe(no_mangle)]
extern "C" fn tracker_open(w: &mut Window, file: *const c_char) {
    w.app.open(path(file))
}
#[unsafe(no_mangle)]
extern "C" fn tracker_modified(w: &mut Window) -> bool {
    w.app.modified()
}
/// What AppKit should ask for next, or 0. The text is a suggested name or a path.
#[unsafe(no_mangle)]
extern "C" fn tracker_request(w: &mut Window, text: *mut c_char, size: usize) -> i32 {
    let Some(r) = w.app.request.take() else {
        return 0;
    };
    let (code, s) = r.code();
    if give(s.as_bytes(), text, size) {
        code
    } else {
        0
    }
}
/// The folder of the current song, where save panels start.
#[unsafe(no_mangle)]
extern "C" fn tracker_folder(w: &mut Window, text: *mut c_char, size: usize) -> bool {
    let folder = w.app.path.as_deref().and_then(Path::parent);
    folder.is_some_and(|p| give(p.as_os_str().as_bytes(), text, size))
}
#[unsafe(no_mangle)]
extern "C" fn tracker_chosen(w: &mut Window, code: i32, file: *const c_char) {
    w.app.chosen(code, path(file))
}
