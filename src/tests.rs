// The editor as it is used: keys and clicks in, a changed song out.
use crate::{
    app::{App, Request, View, command},
    input::{ALT, CTRL, Key, SHIFT, code},
    screen::Screen,
    song::{Cell, Song},
};
use std::path::{Path, PathBuf};

fn f(n: usize) -> Key {
    Key {
        code: code::F[n],
        ..Default::default()
    }
}
fn with(k: Key, mods: u8) -> Key {
    Key { mods, ..k }
}
fn at(code: u16) -> Key {
    Key {
        code,
        ..Default::default()
    }
}
fn ch(c: u8) -> Key {
    // A code that is no note, for typed characters
    Key {
        code: 200,
        ch: c,
        ..Default::default()
    }
}
fn alt(c: u8) -> Key {
    with(ch(c), ALT)
}
fn blank() -> App {
    let mut a = App::new();
    a.command(command::NEW);
    a
}
fn cell(a: &App, row: usize, channel: usize) -> Cell {
    a.song.cell(a.editor.pattern, row, channel)
}
fn temporary(name: &str) -> PathBuf {
    let dir = Path::new(env!("OUT_DIR")).join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn wav() -> Vec<u8> {
    let mut b = crate::sample::wav_header(22050, 1, 16, 400);
    b.extend((0..200i16).flat_map(|i| (i * 100).to_le_bytes()));
    b
}

#[test]
fn solo_restores_previous_mix_across_banks() {
    let mut a = App::new();
    let original = a.mask();
    a.press_key(ch(b'm'));
    assert_eq!(a.mask(), original ^ 1);
    assert!(a.modified());
    a.press_key(at(code::END));
    a.press_key(with(f(10), ALT));
    assert_eq!(a.mask(), !(1u64 << 63));
    Screen::new().draw(&a);
    a.press_key(ch(b's'));
    assert_eq!(a.mask(), original ^ 1);
    a.press_key(at(code::HOME));
    a.press_key(with(f(9), ALT));
    assert_eq!(a.mask(), original);
    assert!(!a.modified());
    a.click(50, 123, true);
    assert_eq!(a.mask(), original ^ 8);
}
#[test]
fn browser_search_and_escape() {
    let mut a = App::new();
    a.path = Some(Path::new(env!("OUT_DIR")).join("DEMO.IT"));
    a.press_key(f(9));
    a.press_key(at(code::HOME));
    a.press_key(ch(b'd'));
    let b = a.browser.as_ref().unwrap();
    assert_eq!(b.list[b.index].name, "DEMO.IT");
    Screen::new().draw(&a);
    a.press_key(at(code::ESCAPE));
    assert!(a.browser.is_none());
    a.press_key(f(1));
    assert!(a.help);
    a.press_key(at(code::ESCAPE));
    assert!(!a.help);
    assert_eq!(a.song.title(), "Low Orbit");
}
#[test]
fn f9_prioritizes_the_library_and_falls_back_if_unavailable() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut a = App::new();
    a.path = Some(root.join("src/other.it"));
    a.set_library(root.join("demo"));
    a.press_key(f(9));
    assert_eq!(a.browser.as_ref().unwrap().dir, root.join("demo"));
    a.press_key(at(code::BACKSPACE));
    assert_eq!(a.browser.as_ref().unwrap().dir, root);
    a.press_key(f(9));
    assert_eq!(a.browser.as_ref().unwrap().dir, root.join("demo"));
    a.set_library(root.join("Cargo.toml"));
    a.press_key(f(9));
    assert_eq!(a.browser.as_ref().unwrap().dir, root.join("src"));
    assert!(a.message.is_empty());
}

#[test]
fn every_field_of_a_cell_can_be_typed_and_undone() {
    let mut a = blank();
    a.put_note(60);
    assert_eq!(a.editor.row, 1);
    a.editor.row = 0;
    a.editor.column = 2;
    for c in b"12" {
        a.press_key(ch(*c))
    }
    a.editor.row = 0;
    a.editor.column = 4;
    for c in b"48" {
        a.press_key(ch(*c))
    }
    a.editor.row = 0;
    a.editor.column = 6;
    a.press_key(ch(b'g'));
    a.editor.row = 0;
    a.editor.column = 7;
    for c in b"a5" {
        a.press_key(ch(*c))
    }
    let full = Cell {
        note: Some(60),
        instrument: 12,
        volume: Some(48),
        effect: 7,
        param: 0xA5,
    };
    assert_eq!(cell(&a, 0, 0), full);
    assert_eq!((a.editor.row, a.current()), (1, 12));
    for (keys, value) in [("b3", 78), ("h9", 212)] {
        (a.editor.row, a.editor.column) = (2, 4);
        for c in keys.bytes() {
            a.press_key(ch(c))
        }
        assert_eq!(cell(&a, 2, 0).volume, Some(value));
    }
    (a.editor.row, a.editor.column) = (3, 4);
    for c in b"`32" {
        a.press_key(ch(*c))
    }
    assert_eq!(cell(&a, 3, 0).volume, Some(160));
    let end = a.song.clone();
    let mut steps = 0;
    while a.modified() {
        a.command(command::UNDO);
        steps += 1;
        assert!(steps < 50);
    }
    assert!(cell(&a, 0, 0).is_empty());
    for _ in 0..steps {
        a.command(command::REDO)
    }
    assert!(a.song.same(&end));
}
#[test]
fn blocks_template_and_multichannel() {
    let mut a = blank();
    a.editor.last.volume = Some(20);
    a.put_note(60);
    a.put_note(64);
    a.editor.row = 0;
    a.press_key(with(at(code::DOWN), SHIFT));
    a.press_key(alt(b'q'));
    assert_eq!(cell(&a, 1, 0).note, Some(65));
    a.press_key(alt(b'c'));
    (a.editor.row, a.editor.channel) = (8, 5);
    a.press_key(alt(b'o'));
    assert_eq!(cell(&a, 9, 5).note, Some(65));
    // A template keeps its intervals and moves on by its own length.
    a.press_key(alt(b'i'));
    a.press_key(alt(b'0'));
    a.put_note(48);
    assert_eq!(cell(&a, 8, 5).note, Some(48));
    assert_eq!(cell(&a, 9, 5).note, Some(52));
    assert_eq!(a.editor.row, 10);
    a.press_key(alt(b'i'));
    a.press_key(alt(b'i'));
    a.press_key(alt(b'1'));
    a.press_key(alt(b'n'));
    a.editor.channel = 9;
    a.press_key(alt(b'n'));
    a.editor.channel = 5;
    a.put_note(50);
    a.put_note(53);
    assert_eq!((a.editor.channel, a.editor.row), (5, 11));
    assert_eq!(cell(&a, 10, 9).note, Some(53));
    // Pressing the slide twice clears the volumes instead.
    a.editor.mark = Some([(0, 0), (1, 0)]);
    a.press_key(alt(b'k'));
    a.press_key(alt(b'k'));
    assert_eq!(cell(&a, 1, 0).volume, None);
    a.press_key(alt(b'z'));
    assert!(cell(&a, 0, 0).is_empty());
}
#[test]
fn pattern_length_and_the_far_corner() {
    let mut a = blank();
    let mut screen = Screen::new();
    a.press_key(f(2));
    for c in b"200" {
        a.press_key(ch(*c))
    }
    a.press_key(at(code::RETURN));
    assert_eq!(a.song.rows(0), 200);
    (a.editor.row, a.editor.channel, a.editor.column) = (199, 63, 8);
    for view in 0..4 {
        a.press_key(alt(b't'));
        a.press_key(at(code::RIGHT));
        a.press_key(at(code::DOWN));
        for column in 0..9 {
            a.editor.column = column;
            screen.draw(&a);
        }
        assert_eq!((a.editor.row, a.editor.channel), (199, 63), "view {view}");
    }
    a.press_key(f(2));
    a.press_key(ch(b'1'));
    a.press_key(at(code::RETURN));
    assert_eq!((a.song.rows(0), a.editor.row, a.editor.top), (1, 0, 0));
    a.command(command::UNDO);
    a.command(command::UNDO);
    assert_eq!(a.song.rows(0), 64);
    screen.draw(&a);
}
#[test]
fn clicks_land_on_the_drawn_column() {
    let mut a = blank();
    for view in 0..4 {
        a.editor.view = view;
        for column in 0..9 {
            a.editor.column = column;
            a.settle();
            let (width, _) = crate::pattern::VIEWS[view];
            let x = 4 + width * 2 + crate::views::offset(view, column, column).unwrap();
            assert_eq!(a.pattern_at(x * 8 + 1, 15 * 8), Some((2, 2, column)));
        }
    }
}
#[test]
fn samples_load_loop_and_renumber() {
    let dir = temporary("samples");
    std::fs::write(dir.join("tone.wav"), wav()).unwrap();
    let mut a = blank();
    a.press_key(f(3));
    a.open(dir.join("tone.wav"));
    assert_eq!(a.song.samples[0].pcm.left.len(), 200);
    a.press_key(at(code::TAB));
    // Turn the loop on, then type a start that lies past its end.
    a.form.on(7);
    a.press_key(at(code::RIGHT));
    a.form.on(8);
    for c in b"900" {
        a.press_key(ch(*c))
    }
    let h = a.song.samples[0].head;
    assert_eq!((h[18] & 16, crate::song::long(&h, 52)), (16, 199));
    a.press_key(at(code::ESCAPE));
    Screen::new().draw(&a);
    a.edit(0, |s| s.pattern_mut(0)[0][0].instrument = 1);
    a.press_key(with(at(code::INSERT), ALT));
    assert_eq!(a.song.sample_name(2), "tone");
    assert_eq!(cell(&a, 0, 0).instrument, 2);
    a.press_key(with(at(code::DELETE), ALT));
    assert_eq!(cell(&a, 0, 0).instrument, 1);
    assert_eq!(a.song.samples.len(), 1);
    a.press_key(alt(b's'));
    for c in b"40" {
        a.press_key(ch(*c))
    }
    a.press_key(at(code::RETURN));
    assert_eq!(cell(&a, 0, 0).instrument, 40);
    assert_eq!(a.song.sample_name(40), "tone");
    // Turning instruments on offers one for each sample.
    a.press_key(f(12));
    a.form.on(9);
    a.press_key(at(code::SPACE));
    a.press_key(ch(b'y'));
    assert!(a.song.instrument_mode());
    assert_eq!(a.song.instruments[39][0x41 + 60], 40);
    a.press_key(alt(b'o'));
    a.press_key(f(4));
    a.instrument = 39;
    a.press_key(alt(b'o'));
    assert_eq!(a.request, Some(Request::SaveInstrument("tone.iti".into())));
    let iti = dir.join("tone.iti");
    a.chosen(5, iti.clone());
    a.instrument = 1;
    a.open(iti);
    assert_eq!(a.song.instrument_name(2), "tone");
    assert_eq!(a.song.instruments[1][0x41], 1);
    assert_eq!(a.song.sample_name(1), "tone");
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn chopping_makes_slices_and_a_pattern_in_time() {
    let mut a = blank();
    a.press_key(f(3));
    // Four clicks, evenly spaced, in a sample that spans 16 rows.
    let mut pcm = vec![0i16; 16000];
    for k in 0..4 {
        for i in 0..1000 {
            pcm[k * 4000 + i] = if i / 20 % 2 == 0 { 9000 } else { -9000 };
        }
    }
    let mut s = crate::sample::Sample::default();
    s.head[18] = 2;
    let mut s = crate::sample::Sample::with(
        s.head,
        crate::sample::Pcm {
            left: pcm.clone(),
            right: None,
        },
    );
    crate::song::put_name(&mut s.head[20..46], "Break");
    a.edit(0, |song| *song.sample_mut(0) = s);
    a.editor.channel = 3;
    a.press_key(alt(b'k'));
    assert_eq!(a.chop.as_ref().unwrap().points, [0, 4000, 8000, 12000]);
    Screen::new().draw(&a);
    a.press_key(at(code::RETURN));
    assert_eq!(a.chop.as_ref().unwrap().points.len(), 5);
    a.press_key(at(code::BACKSPACE));
    a.press_key(alt(b'p'));
    for c in b"32" {
        a.press_key(ch(*c))
    }
    a.press_key(at(code::RETURN));
    assert_eq!((a.view, a.editor.pattern), (View::Pattern, 1));
    assert_eq!(
        (a.song.rows(1), a.song.sample_name(3)),
        (32, "Break 02".into())
    );
    let joined: Vec<i16> = a.song.samples[1..5]
        .iter()
        .flat_map(|s| s.pcm.left.clone())
        .collect();
    assert!(joined == pcm);
    for (n, row) in [0, 8, 16, 24].into_iter().enumerate() {
        let c = cell(&a, row, 3);
        assert_eq!((c.note, c.instrument, c.effect), (Some(60), n as u8 + 2, 0));
    }
    // The samples and the pattern come and go together.
    a.command(command::UNDO);
    assert_eq!((a.song.samples.len(), a.song.patterns.len()), (1, 1));
    // Undoing the sample itself while it is being chopped closes the chop.
    a.press_key(f(3));
    a.press_key(alt(b'k'));
    a.command(command::UNDO);
    Screen::new().draw(&a);
    a.press_key(at(code::SPACE));
    assert!(a.chop.is_none());
    a.command(command::REDO);
    // With instruments on, one instrument holds every slice.
    a.press_key(f(3));
    a.enable_instruments(true);
    a.press_key(alt(b'k'));
    a.press_key(alt(b'k'));
    assert_eq!(a.song.instrument_name(2), "Break");
    assert_eq!(a.song.instruments[1][0x40 + 63 * 2..][..2], [60, 5]);
}
#[test]
fn envelope_points_stay_in_order() {
    let mut a = blank();
    a.press_key(f(4));
    a.press_key(f(4));
    assert_eq!(a.tab, 1);
    a.press_key(at(code::TAB));
    a.press_key(at(code::TAB));
    assert!(a.lower);
    a.press_key(at(code::RETURN));
    a.press_key(with(at(code::DOWN), SHIFT));
    for _ in 0..20 {
        a.press_key(with(at(code::LEFT), ALT))
    }
    let b = a.ins();
    let at_ = |n: usize| (b[0x136 + n * 3], crate::song::word(&b[..], 0x137 + n * 3));
    assert_eq!(
        (b[0x131], at_(0), at_(1), at_(2)),
        (3, (64, 0), (56, 1), (64, 100))
    );
    for tab in 0..4 {
        a.set_tab(tab);
        Screen::new().draw(&a);
        a.click(400, 250, false);
        a.drag(639, 390);
        Screen::new().draw(&a);
    }
}
#[test]
fn orders_channels_message_and_macros() {
    let mut a = blank();
    a.press_key(f(11));
    for c in b"012+3" {
        a.press_key(ch(*c))
    }
    assert_eq!(a.song.orders, [12, 254, 3]);
    a.press_key(at(code::DOWN));
    a.press_key(ch(b'n'));
    assert_eq!(a.song.orders, [12, 254, 3, 4]);
    a.press_key(at(code::TAB));
    a.press_key(ch(b's'));
    assert_eq!(a.song.head[64], 100);
    a.press_key(at(code::LEFT));
    assert_eq!(a.song.head[64], 64);
    a.press_key(f(11));
    for c in b"40" {
        a.press_key(ch(*c))
    }
    assert_eq!(a.song.head[128], 40);
    a.press_key(with(f(9), SHIFT));
    for c in b"Hi there" {
        a.press_key(ch(*c))
    }
    a.press_key(at(code::RETURN));
    a.press_key(ch(b'?'));
    assert_eq!(**a.song.message, *b"Hi there\r?");
    a.press_key(at(code::UP));
    a.press_key(at(code::BACKSPACE));
    assert_eq!(**a.song.message, *b"i there\r?");
    Screen::new().draw(&a);
    a.press_key(with(f(1), SHIFT));
    a.form.on(4);
    a.press_key(ch(b'0'));
    assert_eq!(&a.song.midi[9 * 32..9 * 32 + 9], b"F0F000z0\0");
    Screen::new().draw(&a);
}
#[test]
fn saving_keeps_a_backup_and_reopens_the_same() {
    let dir = temporary("save");
    let path = dir.join("song.it");
    std::fs::write(&path, b"before").unwrap();
    let mut a = App::new();
    a.command(command::SAVE);
    assert_eq!(a.request, Some(Request::Save("Low Orbit.it".into())));
    a.put_note(61);
    a.mix(false);
    assert!(a.modified());
    a.chosen(1, dir.join("song"));
    assert!(!a.modified(), "{}", a.message);
    a.put_note(62);
    a.command(command::SAVE);
    assert_eq!(std::fs::read(dir.join("song.it.bak")).unwrap(), b"before");
    let again = Song::read(&path).unwrap();
    assert!(again.patterns == a.song.patterns && again.muted() == a.muted);
    // Nothing is lost without an answer.
    a.put_note(63);
    a.load(path.clone());
    assert!(a.dialog.is_some());
    a.press_key(ch(b'n'));
    assert!(a.modified());
    a.load(path);
    a.press_key(ch(b'y'));
    for _ in 0..200 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        a.tick(0.);
        if !a.modified() {
            break;
        }
    }
    assert!(a.song.same(&again));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn random_input_never_breaks_a_song() {
    let mut a = App::new();
    a.set_library(env!("CARGO_MANIFEST_DIR").into());
    let mut screen = Screen::new();
    let mut seed = 7u32;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 12) % n
    };
    for i in 0..30_000 {
        let k = Key {
            code: next(128) as u16,
            ch: next(127) as u8,
            mods: [0, 0, 0, SHIFT, ALT, ALT, CTRL, ALT | SHIFT][next(8) as usize],
            repeat: false,
        };
        // Leave out what reads the disk or needs an audio device.
        let f = code::F.iter().skip(1).position(|&c| c == k.code);
        if matches!(f, Some(4..=6 | 8)) || k.enter() && a.view != View::Message {
            continue;
        }
        if k.ch == b' ' && a.view == View::Info || a.browser.is_some() {
            a.browser = None;
            continue;
        }
        match next(12) {
            0 => a.click(next(640) as usize, next(376) as usize, false),
            1 => a.drag(next(640) as usize, next(400) as usize),
            2 => a.show(
                [
                    View::Pattern,
                    View::Samples,
                    View::Instruments,
                    View::Orders,
                    View::Vars,
                    View::Message,
                    View::Midi,
                ][next(7) as usize],
            ),
            _ => a.press_key(k),
        }
        if let Some(d) = &mut a.dialog
            && let Some(t) = &mut d.text
            && t.len() > 4
        {
            t.truncate(4)
        }
        if i % 16 == 0 {
            screen.draw(&a)
        }
        if i % 500 == 0 {
            let data = a.song.save(false).unwrap();
            let again = Song::parse(&data, String::new()).unwrap();
            assert!(again.warning.is_none(), "step {i}: {:?}", again.warning);
            assert!(again.patterns == a.song.patterns, "step {i}");
            assert!(again.instruments == a.song.instruments, "step {i}");
        }
    }
}

#[test]
fn synthesizer_makes_a_playable_instrument() {
    let mut a = blank();
    a.press_key(f(3));
    // Without instruments it makes one sample.
    a.press_key(alt(b'y'));
    assert!(a.synth.open);
    Screen::new().draw(&a);
    a.press_key(alt(b'y'));
    assert_eq!(a.song.samples.len(), 1);
    assert!(!a.synth.open && a.song.instruments.is_empty());
    a.command(command::UNDO);
    a.enable_instruments(false);
    a.press_key(f(4));
    a.press_key(alt(b'y'));
    // Down from the bass presets to a lead, then change a setting.
    a.press_key(at(code::DOWN));
    a.press_key(at(code::DOWN));
    assert_eq!(crate::synth::name(&a.synth.patch), "Singing Lead");
    a.press_key(at(code::TAB));
    let before = a.synth.patch;
    a.press_key(at(code::RIGHT));
    assert_eq!(a.synth.patch[26], before[26] + 1);
    a.press_key(at(code::ESCAPE));
    assert!(a.synth.open && a.form.focus.is_none());
    a.press_key(alt(b'y'));
    assert_eq!((a.view, a.instrument), (View::Instruments, 0));
    assert_eq!(a.song.instrument_name(1), "Singing Lead");
    assert_eq!(a.song.samples.len(), 6);
    let v = a.song.instruments[0].clone();
    assert_eq!([30, 60, 90].map(|k| v[0x41 + k * 2]), [2, 4, 6]);
    // One change makes all of it.
    a.command(command::UNDO);
    assert!(a.song.samples.is_empty() && a.song.instruments.is_empty());
}

#[test]
fn radio_moves_through_songs_and_spares_your_work() {
    use crate::{
        radio::{Found, Track},
        song::{DEMO, Song},
    };
    let found = |title: &str| {
        let track = Track::new(&format!("Impulsetracker/Someone/{title}.it"), DEMO.to_vec());
        Some(Found {
            track: track.into(),
            song: Song::parse(DEMO, format!("{title}.it")).unwrap(),
        })
    };
    let title = |a: &App| a.radio.track().unwrap().title.clone();
    let dir = temporary("radio");
    let mut a = App::new();
    a.set_library(dir.clone());
    // Unsaved work comes first.
    a.press_key(ch(b'm'));
    a.press_key(ch(b'r'));
    assert!(a.dialog.is_some() && !a.radio.on);
    a.press_key(ch(b'y'));
    assert!(a.radio.on && a.radio.waiting);
    Screen::new().draw(&a);
    a.radio.next = found("one");
    a.tick(0.);
    assert_eq!((title(&a), a.path.is_none()), ("one".into(), true));
    assert!(!a.modified() && !a.radio.waiting);
    a.radio.next = found("two");
    a.press_key(ch(b'n'));
    assert_eq!((title(&a), &a.song.file[..]), ("two".into(), "two.it"));
    a.press_key(ch(b'p'));
    assert_eq!(title(&a), "one");
    a.press_key(ch(b'n'));
    assert_eq!(title(&a), "two");
    a.press_key(ch(b'k'));
    assert!(dir.join("Someone - two.it").is_file());

    // The song goes on when it repeats or ends, but not under a question.
    let mut heard = a.frame;
    heard.status.mode = 1;
    heard.scope[0] = 1000;
    a.radio_heard(&heard, false);
    assert_eq!(title(&a), "two");
    a.radio.next = found("three");
    a.press_key(f(2));
    a.press_key(f(2));
    assert!(a.dialog.is_some());
    a.radio_heard(&heard, true);
    assert_eq!(title(&a), "two");
    a.press_key(at(code::ESCAPE));
    a.radio_heard(&heard, true);
    assert_eq!(title(&a), "three");

    // A song you changed stays until you decide what to do with it.
    a.edit(0, |s| crate::song::put_name(&mut s.head[4..30], "Mine"));
    a.radio.next = found("four");
    a.show(View::Info);
    a.press_key(ch(b'n'));
    assert_eq!(title(&a), "three");
    a.radio_heard(&heard, true);
    assert!(!a.radio.on && a.song.title() == "Mine" && a.modified());

    // Opening or saving anything else ends the radio.
    a.command(command::UNDO);
    a.press_key(ch(b'r'));
    assert!(a.radio.on);
    a.radio.next = found("five");
    a.tick(0.);
    a.save_as();
    assert!(a.take_request().is_some() && !a.radio.on);
    std::fs::remove_dir_all(dir).unwrap();
}
