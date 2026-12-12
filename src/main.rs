mod app;
mod motion;
mod player;
mod screen;
mod song;
use song::Song;
use std::path::Path;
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
        Some("--check" | "--probe") => {
            let song = Song::read(Path::new(&args.next().ok_or("Missing file")?))?;
            if mode == Some("--check") {
                player::check(song)?
            } else {
                let mut p = player::Player::play(&song, song.muted, true)?;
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
    fn run_window(window: *mut std::ffi::c_void);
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
extern "C" fn tracker_key(w: &mut Window, key: u16, ascii: u8, option: bool) {
    w.app.key(key, ascii, option)
}
#[unsafe(no_mangle)]
extern "C" fn tracker_click(w: &mut Window, x: u32, y: u32, double: bool) {
    w.app.click(x as usize, y as usize, double)
}
#[unsafe(no_mangle)]
extern "C" fn tracker_open(w: &mut Window, file: *const std::ffi::c_char) {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::OsStr::from_bytes(unsafe { std::ffi::CStr::from_ptr(file) }.to_bytes());
    w.app.load(path.into())
}
