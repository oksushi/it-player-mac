# IT Player for Mac

An unofficial macOS player and tracker for Impulse Tracker (.IT) music.
Play a song and watch its notes and channel meters, or write one: edit
patterns, samples, instruments and orders with the original's keys, chop
loops, and make sounds with a built-in synthesizer. Then save it as an .IT
file or take it to Ableton Live. It needs no DOS emulator.

**[Download the latest version](https://github.com/oksushi/it-player-mac/releases/latest)**
for M-series Macs running macOS 11 or later. The app is not notarized, so
follow [Apple's steps](https://support.apple.com/en-us/102445) to open it the
first time.

See the [IT Player for Mac wiki](https://github.com/oksushi/it-player-mac/wiki)
for installation instructions, illustrated tutorials and example files.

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

Use **Command-O** to choose an .IT file in Finder or drop a file
or folder on the window. Press **F9** for the built-in browser. Start
typing a filename, press **Return** to load, then **F5** to play. On a
Mac keyboard you may need to hold **fn** for the function keys.

| Keys | Action |
| --- | --- |
| F1 | Keys for the current screen |
| F2 / F3 / F4 | Pattern, samples, instruments |
| F11 / F12 | Orders and channels, song variables |
| Shift-F9 / Shift-F1 | Song message, MIDI and Ableton Live |
| F5 / F6 / F7 / F8 | Play the song, this pattern, from here / stop |
| F9 / F10 / Command-S | Load / save as / save |
| Option-F9 / Option-F10 | Mute / solo the channel |
| Command-Z / Shift-Command-Z | Undo / redo |

On the playing screen, **Space** plays or stops, the arrows select a
channel, and **M** and **S** mute or solo it. Command-1 to Command-8 also
switch screens, which helps when macOS keeps a function key for itself.

### Radio

Press **R** on the playing screen, or **Command-R** anywhere, to hear random
Impulse Tracker songs from the [Modland](https://modland.com) archive. The next
song starts when one ends or begins to repeat, or after ten minutes.

| Keys | Action |
| --- | --- |
| N / P | Next / previous song |
| K | Keep the song in your [library](#choose-a-library), or in `Music/IT Player for Mac` |
| R | Turn the radio off |

Every song opens like any other, so you can look through its patterns and
samples. If you change one, the radio waits for you. The app downloads
Modland's song list about once a month, and one song ahead while you listen.
The songs belong to their artists. This project is not connected with Modland.

## Write music

Notes use two rows of the keyboard as a piano, from Z and from Q. Option
takes the place of Alt for block commands: Option-B and Option-E mark a
block, Option-C copies and Option-P pastes. Shift with the arrows or a
mouse drag also marks. While a song plays the cursor follows it, so notes
are recorded as you play them. Control-F turns that off.

To chop a loop, select it in the sample list (**F3**) and press **Alt-K**.
The app finds the hits; **-** and **+** change how many, **Alt-E** cuts equal
slices, and double-clicking the waveform adds a cut that you can drag. Then
**Alt-K** turns the slices into samples, or **Alt-P** also writes a pattern
that plays the loop in time with the song. When the song uses instruments, the
slices are also laid out on the keys of a new one, from C-5 up.

To make a sound from nothing, press **Alt-Y** in the sample or instrument
list. This opens a synthesizer modelled on the Minimoog Model D: three
oscillators and noise through its ladder filter. Pick a preset with the
arrows, play it on the note keys, and press **Tab** to change its settings.
**Alt-Y** again turns it into an instrument with a sample for each octave, or
into one sample when the song has no instruments. The result is ordinary .IT
data. The synthesizer's settings are not saved with the song. The wiki has a
[walkthrough](https://github.com/oksushi/it-player-mac/wiki/Synthesizing-a-sound).

Press **Return** in the sample or instrument list to load WAV, AIFF, ITS
and ITI files, or to look inside another .IT file and take a sound from it.

Saving replaces the file only when the new one is complete. The first save
over an existing file in a session also keeps the old version beside it as
`<name>.it.bak`.

## Use it with Ableton Live

**Export for Ableton Live** (Command-E) makes a new folder with:

- `Full mix.wav` and a WAV stem for each channel, all the same length
- `Notes.mid`, with one track for each instrument
- every sample as a WAV file
- `Read me.txt`, with the tempo to set and the steps to follow

Mutes and solo apply to the export. Slides, vibrato and other tracker
effects are in the audio but not in the MIDI file.

**Live link.** While the app is open it offers a MIDI port called
*Impulse Tracker*. On the Shift-F1 screen you can:

- send notes from every channel, or only from instruments that have a MIDI
  channel set on F4. Those play in Live and stay silent in the tracker
- send MIDI clock, so that Live can follow the tracker's tempo
- play and record from a MIDI keyboard or from a track in Live
- start and stop the tracker with Live's transport

In Live, enable the port for Track or Sync in the MIDI settings. The
tracker sends clock but does not follow the tempo of incoming clock. The
MIDI port and export files are tested without Live itself.

The same export runs from a terminal as
`it-player-mac --export-live <file.it> <folder>`.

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

The native replay code runs in a separate process that cannot use the
network, write files, start programs or read your home folder. This limits
what a harmful module could do, but it is not a guarantee, so prefer sources
you trust. The player
accepts classic IMPM files up to 64 MiB and limits decoded samples to
128 MiB. It can repair some invalid sample loops or offsets in memory.
Missing samples may play as silence.

Not included: OPL and other hardware drivers, Scream Tracker 3 and
FastTracker 2 files, the DOS sample libraries, and Impulse Tracker's
separate track view layout. Stereo samples keep both sides when a song is
saved, but the SB16 mixer plays only the left one.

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
