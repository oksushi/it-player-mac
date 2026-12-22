# Credits and redistribution

IT Player for Mac is an unofficial player. The [BSD 3-Clause license](LICENSE)
covers the new player and editor code and generated demo. Existing works retain
their respective copyrights and license terms.

## Impulse Tracker

Copyright (c) 2024, Jeffrey Lim. [BSD 3-Clause terms](licenses/impulse-tracker.txt).

[Upstream revision 58c44e4](https://github.com/jthlim/impulse-tracker/tree/58c44e48dfdf479b186db17df0f2fa494b8c9aa9)
provides the file format reference and screen palette. The player uses
the camouflage palette from IT_S.ASM and a new Rust implementation of
the interface. Its release documents describe the editor's keys. The replay engine also incorporates material from the
original tracker. This repository omits the DOS distribution, icon,
tutorial music and sample recordings.

## it2play

Copyright (c) 2022-2025, Olav Sørensen. All rights reserved.
[BSD 3-Clause terms](vendor/it2play/LICENSE).

The C replay engine is a subset of [upstream revision 4ff2781](https://github.com/8bitbubsy/it2play/tree/4ff2781db8e782a47625f676ab5df62e39367278).
Local changes add a read-only tick position accessor, a tick callback and
a clean ramp for exported notes in `it2drivers/sb16mmx.c`. They add idle,
pattern and single-pass playback, free notes and position callbacks in
`it_music.c`, add one sample slot in `it_structs.h` for notes sent to MIDI,
and limit `it_d_rm.c` to IT loading. The standalone
player, upstream audio backends, S3M loader and MMCMP decompressor are
omitted. This project supplies its own audio bridge.

## Synthesizer

`src/synth.rs` is new code. Its component values were read from the schematics
in Moog Music's Minimoog Model D service manual, and its filter follows the
equations in S. D'Angelo and V. Välimäki, "Generalized Moog Ladder Filter:
Part I", IEEE/ACM TASLP 22(12), 2014. Neither document is included here.
Minimoog and Moog are trademarks of their owner, which has no connection with
this project.

## Radio

The radio downloads songs from the [Modland](https://modland.com) archive when a
listener asks for them. This repository and the app contain none of them. Each
song belongs to its artist, and Modland has no connection with this project.

## Building from source

Cargo resolves the Rust dependencies pinned in Cargo.lock. The project
does not redistribute an Apple SDK. Use your own licensed development tools.

The packaging script includes the project and both upstream BSD notices
in Contents/Resources. Dependencies.txt collects available license texts
from Cargo sources, including the Unicode license for unicode-ident.
For crates without packaged license files, it uses the following materials.

- [dasp_sample](https://github.com/RustAudio/dasp/blob/97c3bb9b2363c0b46ac1633858bf1054fd02a980/LICENSE-MIT)
  uses the [upstream MIT notice](licenses/dasp-MIT.txt).
- The objc2 family uses the MIT option described in the
  [upstream license notes](licenses/objc2.md), including their discussion
  of SDK-derived bindings. The package includes those notes and the
  [MIT text with contributor attribution](licenses/objc2-MIT.txt).

Keep the applicable copyright notices, license conditions and disclaimers
with redistributions. Do not use upstream copyright holders' or contributors'
names to imply endorsement. Music loaded by a user is separate from the
player and remains subject to its own rights.
