// Limits for the processes that run the C replay engine. A module that takes
// over the engine can still make noise, but it cannot reach files or the network.
use std::ffi::{CStr, c_char, c_int};

// Reading system files stays possible, because Core Audio loads its parts late.
const PROFILE: &CStr = cr#"(version 1)
(allow default)
(deny network*)
(deny file-write*)
(deny file-read*
    (subpath "/Users")
    (subpath "/Volumes")
    (subpath "/private/tmp")
    (subpath "/private/var/folders"))
(deny process-exec*)
(deny process-fork)
(deny signal (target others))
(deny process-info* (target others))
(deny appleevent-send)
(deny iokit-open*)
(deny mach-lookup)
(allow mach-lookup (global-name-regex #"^com\.apple\.audio\."))
"#;

unsafe extern "C" {
    // Apple calls this deprecated and offers nothing else for a helper process
    // without its own bundle and signature.
    fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
}

/// Give up access for the rest of this process. Files that are already open
/// keep working.
pub fn enter() -> Result<(), &'static str> {
    let mut error = std::ptr::null_mut();
    if unsafe { sandbox_init(PROFILE.as_ptr(), 0, &mut error) } == 0 {
        return Ok(());
    }
    if !error.is_null() {
        eprintln!("{}", unsafe { CStr::from_ptr(error) }.to_string_lossy());
    }
    Err("Could not start the sandbox")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        player,
        song::{DEMO, Song},
    };
    use std::{env, fs, io::Write, net, process::Command};

    #[test]
    fn engine_runs_without_files_or_network() {
        // The limits are permanent, so they get a process of their own.
        let out = Command::new(env::current_exe().unwrap())
            .args(["--exact", "sandbox::tests::confined", "--ignored"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    #[test]
    #[ignore = "run by engine_runs_without_files_or_network"]
    fn confined() {
        let song = Song::parse(DEMO, String::new()).unwrap();
        let server = net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let path = env::temp_dir().join(format!("sandbox-{}", std::process::id()));
        let mut open = fs::File::create(&path).unwrap();
        // All of these work before the limits, so a failure after them means something.
        assert!(net::TcpStream::connect(at).is_ok() && fs::read(source).is_ok());
        assert!(Command::new("/usr/bin/true").status().is_ok());
        enter().unwrap();
        assert!(net::TcpStream::connect(at).is_err());
        assert!(fs::read(source).is_err() && fs::read(&path).is_err());
        assert!(fs::write(path.with_extension("new"), "x").is_err());
        assert!(fs::remove_file(&path).is_err());
        assert!(Command::new("/usr/bin/true").status().is_err());
        open.write_all(b"still open").unwrap();
        player::check(song).unwrap();
    }
}
