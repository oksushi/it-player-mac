# IT Player for Mac

An unofficial, read-only macOS player for Impulse Tracker (.IT) music.
Watch notes scroll past, follow the channel meters, and mute or solo individual
parts while a song plays. The player opens local files and needs no DOS emulator.

## Build and play

Use a recent stable Rust toolchain, Python 3 and the Xcode Command Line
Tools on macOS. The build runs on the host architecture and has been
tested on Apple silicon.

```sh
cargo test --locked
native/package.sh
open "target/IT Player for Mac.app"
```

The app is signed locally for development. On first launch, press **Space**
to play *Low Orbit*. The build synthesizes its audio and writes the notes
from [demo/mod.rs](demo/mod.rs). After you load your own music, the app
reopens the last song on launch.

Use **Command-O** to choose a trusted .IT file in Finder or drop a file
or folder on the window. Press **F9** for the built-in browser. Start
typing a filename, press **Return** to load, then **F5** to play. On a
Mac keyboard you may need to hold **fn** for the function keys.

| Keys | Action |
| --- | --- |
| Space | Play or stop |
| F5 / F8 | Play from the beginning / stop |
| Arrows / Page Up / Page Down | Select a channel / move 16 channels |
| M / Option-F9 | Toggle mute on the selected channel |
| S / Option-F10 | Solo or restore the previous mix |
| Backspace / Escape | Parent directory / cancel |
| F1 | Keyboard help |

### Choose a library

F9 starts in the current song's folder. For a fixed library, save its
absolute path on one line in a plain text file called `module-folder`
in `~/Library/Application Support/IT Player for Mac/` and restart the
app. This folder also contains the `last-module` preference. If the
library is unavailable, F9 tries the current song's folder and then
your home folder. For cloud storage, make files available locally if
loading stalls.

## Playback and limitations

Rust reads the pattern data and draws a 640×400 display. AppKit handles
the window and keyboard. A separate process runs the it2play SB16 MMX
mixer with Core Audio. On macOS 14 and later a display link drives
animation. Earlier systems use a timer.

Use trusted modules only. The native replay code runs with the user's
permissions and the worker process has no security sandbox. The player
accepts classic IMPM files up to 64 MiB and limits decoded samples to
128 MiB. It can repair some invalid sample loops or offsets in memory.
Missing samples may play as silence. The player never writes to a song.

For an offline mixer check, run `cargo run --locked -- --check <file.it>`
with a song that starts audibly. The check renders a short passage,
mutes all channels, and verifies that sound returns.

## Contributing

[Report a bug or suggest a feature](https://github.com/oksushi/it-player-mac/issues/new/choose)
or [send a pull request](CONTRIBUTING.md). For security concerns, use
[private reporting](SECURITY.md).

## Credits and licenses

Based on Jeffrey Lim's [Impulse Tracker](https://github.com/jthlim/impulse-tracker)
and Olav Sørensen's [it2play](https://github.com/8bitbubsy/it2play).
This is an independent project. No upstream endorsement is implied.

See [LICENSE](LICENSE) for the BSD 3-Clause terms for this project's
contributions and [NOTICE.md](NOTICE.md) for upstream notices and changes.
