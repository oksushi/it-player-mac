// Keys as they arrive from AppKit. Notes and function keys use the physical
// key, so they stay in place on any keyboard layout. Text uses the character.
pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const ALT: u8 = 4;
pub const CMD: u8 = 8;

#[derive(Clone, Copy, Default, Debug)]
pub struct Key {
    pub code: u16,
    pub ch: u8,
    pub mods: u8,
    pub repeat: bool,
}
pub mod code {
    pub const RETURN: u16 = 36;
    pub const ENTER: u16 = 76;
    pub const TAB: u16 = 48;
    pub const SPACE: u16 = 49;
    pub const BACKSPACE: u16 = 51;
    pub const ESCAPE: u16 = 53;
    pub const INSERT: u16 = 114;
    pub const DELETE: u16 = 117;
    pub const HOME: u16 = 115;
    pub const END: u16 = 119;
    pub const PAGE_UP: u16 = 116;
    pub const PAGE_DOWN: u16 = 121;
    pub const LEFT: u16 = 123;
    pub const RIGHT: u16 = 124;
    pub const DOWN: u16 = 125;
    pub const UP: u16 = 126;
    pub const PAD_PLUS: u16 = 69;
    pub const PAD_MINUS: u16 = 78;
    pub const PAD_TIMES: u16 = 67;
    pub const PAD_DIVIDE: u16 = 75;
    pub const F: [u16; 13] = [0, 122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
}
// Two rows of piano keys, starting at Z and Q.
const PIANO: [&[u16]; 2] = [
    &[6, 1, 7, 2, 8, 9, 5, 11, 4, 45, 38, 46],
    &[
        12, 19, 13, 20, 14, 15, 23, 17, 22, 16, 26, 32, 34, 25, 31, 29, 35,
    ],
];
impl Key {
    pub fn shift(&self) -> bool {
        self.mods & SHIFT != 0
    }
    pub fn ctrl(&self) -> bool {
        self.mods & CTRL != 0
    }
    pub fn alt(&self) -> bool {
        self.mods & ALT != 0
    }
    pub fn plain(&self) -> bool {
        self.mods & (CTRL | ALT | CMD) == 0
    }
    pub fn lower(&self) -> u8 {
        self.ch.to_ascii_lowercase()
    }
    pub fn enter(&self) -> bool {
        self.code == code::RETURN || self.code == code::ENTER
    }
    /// A printable character typed without a command modifier.
    pub fn text(&self) -> Option<u8> {
        (self.plain() && (32..127).contains(&self.ch)).then_some(self.ch)
    }
    pub fn digit(&self) -> Option<u8> {
        self.text().filter(u8::is_ascii_digit).map(|c| c - b'0')
    }
    pub fn hex(&self) -> Option<u8> {
        self.text()
            .and_then(|c| (c as char).to_digit(16))
            .map(|v| v as u8)
    }
    pub fn note(&self, octave: u8) -> Option<u8> {
        if !self.plain() {
            return None;
        }
        PIANO.iter().enumerate().find_map(|(row, keys)| {
            let i = keys.iter().position(|&c| c == self.code)?;
            let n = (octave as usize + row) * 12 + i;
            (n < 120).then_some(n as u8)
        })
    }
    /// How far a list movement key goes, as (rows, to an end).
    pub fn step(&self, page: usize) -> Option<isize> {
        Some(match self.code {
            code::UP => -1,
            code::DOWN => 1,
            code::PAGE_UP => -(page as isize),
            code::PAGE_DOWN => page as isize,
            code::HOME => isize::MIN / 2,
            code::END => isize::MAX / 2,
            _ => return None,
        })
    }
}
pub fn moved(index: usize, by: isize, len: usize) -> usize {
    (index as isize + by).clamp(0, len as isize - 1) as usize
}
