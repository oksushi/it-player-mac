// ITTECH.TXT: all offsets are little-endian, relative to the start of the file.
// Headers stay as raw bytes so that editing one field keeps everything else.
use crate::sample::{self, Pcm, Sample};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const DEMO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/DEMO.IT"));
pub const LIMIT: usize = 64 * 1024 * 1024;
/// What one song may hold once its samples are unpacked.
pub const PCM_LIMIT: usize = 128 * 1024 * 1024;
pub const MIDI_SIZE: usize = (9 + 16 + 128) * 32;
pub const MAX_ROWS: usize = 200;
pub const MESSAGE_MAX: usize = 7999;
pub type Result<T> = std::result::Result<T, &'static str>;
const BAD: &str = "Damaged or truncated IT file";

pub type Row = [Cell; 64];
pub type Pattern = Vec<Row>;
pub type Instrument = Arc<[u8; 554]>;

#[derive(Clone)]
pub struct Song {
    pub file: String,
    pub warning: Option<String>,
    pub head: [u8; 192],
    /// 0-199 patterns, 254 "+++", 255 "---". Trailing end marks are implied.
    pub orders: Vec<u8>,
    pub instruments: Vec<Instrument>,
    pub samples: Vec<Sample>,
    pub patterns: Vec<Arc<Pattern>>,
    pub message: Arc<Vec<u8>>,
    pub midi: Arc<Vec<u8>>,
}

#[derive(Default, Copy, Clone, PartialEq, Eq, Debug)]
pub struct Cell {
    pub note: Option<u8>,
    pub instrument: u8,
    pub volume: Option<u8>,
    pub effect: u8,
    pub param: u8,
}
impl Cell {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

pub fn word(b: &[u8], i: usize) -> usize {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap()) as usize
}
pub fn long(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize
}
pub fn put16(b: &mut [u8], i: usize, v: usize) {
    b[i..i + 2].copy_from_slice(&(v as u16).to_le_bytes())
}
pub fn put32(b: &mut [u8], i: usize, v: usize) {
    b[i..i + 4].copy_from_slice(&(v as u32).to_le_bytes())
}
pub fn name(b: &[u8]) -> String {
    b.iter()
        .take_while(|&&v| v != 0)
        .map(|&v| {
            if (32..127).contains(&v) {
                v as char
            } else {
                ' '
            }
        })
        .collect::<String>()
        .trim_end()
        .into()
}
pub fn put_name(b: &mut [u8], text: &str) {
    b.fill(0);
    let n = b.len() - 1;
    for (dst, c) in b[..n].iter_mut().zip(text.chars()) {
        *dst = if (' '..='~').contains(&c) {
            c as u8
        } else {
            b'?'
        };
    }
}

pub fn unpack(rows: usize, packed: &[u8]) -> Result<Pattern> {
    let mut result = vec![[Cell::default(); 64]; rows];
    if packed.is_empty() {
        return Ok(result);
    }
    let mut masks = [0u8; 64];
    let mut previous = [Cell::default(); 64];
    let mut bytes = packed.iter().copied();
    let mut next = || bytes.next().ok_or(BAD);
    for row in &mut result {
        loop {
            let tag = next()?;
            if tag == 0 {
                break;
            }
            let ch = (tag & 127) as usize;
            if !(1..=64).contains(&ch) {
                return Err(BAD);
            }
            let i = ch - 1;
            if tag & 128 != 0 {
                masks[i] = next()?
            }
            let m = masks[i];
            let old = &mut previous[i];
            if m & 1 != 0 {
                old.note = Some(next()?)
            }
            if m & 2 != 0 {
                old.instrument = next()?;
                if old.instrument > 100 {
                    return Err(BAD);
                }
            }
            if m & 4 != 0 {
                old.volume = Some(next()?);
            }
            if m & 8 != 0 {
                old.effect = next()?;
                old.param = next()?;
            }
            if m & 0x11 != 0 {
                row[i].note = old.note
            }
            if m & 0x22 != 0 {
                row[i].instrument = old.instrument
            }
            if m & 0x44 != 0 {
                row[i].volume = old.volume
            }
            if m & 0x88 != 0 {
                row[i].effect = old.effect;
                row[i].param = old.param
            }
        }
    }
    Ok(result)
}

pub fn pack(pattern: &[Row]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut masks = [0u8; 64];
    let mut previous: [[Option<(u8, u8)>; 4]; 64] = [[None; 4]; 64];
    for row in pattern {
        for (i, c) in row.iter().enumerate() {
            if c.is_empty() {
                continue;
            }
            let fields = [
                c.note.map(|v| (v, 0)),
                (c.instrument != 0).then_some((c.instrument, 0)),
                c.volume.map(|v| (v, 0)),
                (c.effect != 0 || c.param != 0).then_some((c.effect, c.param)),
            ];
            let mut mask = 0;
            for (k, field) in fields.iter().enumerate() {
                if field.is_some() {
                    mask |= if previous[i][k] == *field { 16 } else { 1 } << k;
                }
            }
            if mask == masks[i] {
                out.push(i as u8 + 1);
            } else {
                out.extend([i as u8 + 129, mask]);
                masks[i] = mask;
            }
            for (k, field) in fields.iter().enumerate() {
                if mask & (1 << k) != 0
                    && let Some((a, b)) = *field
                {
                    out.push(a);
                    if k == 3 {
                        out.push(b)
                    }
                    previous[i][k] = *field;
                }
            }
        }
        out.push(0);
    }
    out
}

fn pattern(b: &[u8], start: usize) -> Result<Pattern> {
    if start == 0 {
        return unpack(64, &[]);
    }
    let header = b.get(start..start + 8).ok_or(BAD)?;
    let rows = word(header, 2);
    if !(1..=MAX_ROWS).contains(&rows) {
        return Err("Unsupported pattern length");
    }
    unpack(
        rows,
        b.get(start + 8..start + 8 + word(header, 0)).ok_or(BAD)?,
    )
}

pub fn blank_instrument() -> Instrument {
    let mut b = [0u8; 554];
    b[..4].copy_from_slice(b"IMPI");
    b[0x17] = 60;
    b[0x18] = 128;
    b[0x19] = 32 | 128;
    put16(&mut b, 0x1C, 0x214);
    // No MIDI program or bank change
    b[0x3D] = 255;
    put16(&mut b, 0x3E, 0xFFFF);
    for i in 0..120 {
        b[0x40 + i * 2] = i as u8;
    }
    for (p, level) in [(0x130, 64), (0x182, 0), (0x1D4, 0)] {
        b[p + 1] = 2;
        b[p + 6] = level;
        b[p + 9] = level;
        b[p + 10] = 100;
    }
    Arc::new(b)
}

/// Accept both current and version 1 instruments. The latter are upgraded.
pub fn instrument(b: &[u8], old: bool) -> Result<Instrument> {
    if b.len() < if old { 554 } else { 547 } || &b[..4] != b"IMPI" {
        return Err(BAD);
    }
    let mut v = [0u8; 554];
    if !old {
        let n = b.len().min(554);
        v[..n].copy_from_slice(&b[..n]);
        for p in [0x130, 0x182, 0x1D4] {
            v[p + 1] = v[p + 1].min(25);
        }
    } else {
        v = *blank_instrument();
        v[4..17].copy_from_slice(&b[4..17]);
        v[0x11] = b[0x1A].min(3);
        v[0x12] = b[0x1B].min(1);
        put16(&mut v, 0x14, word(b, 0x18) * 2);
        v[0x16] = 0;
        v[0x17] = 60;
        v[0x20..0x3A].copy_from_slice(&b[0x20..0x3A]);
        v[0x40..0x130].copy_from_slice(&b[0x40..0x130]);
        v[0x130] = b[0x11] & 7;
        v[0x132..0x136].copy_from_slice(&b[0x12..0x16]);
        let mut n = 0;
        while n < 25 && b[0x1F8 + n * 2] != 255 {
            v[0x136 + n * 3] = b[0x1F9 + n * 2];
            put16(&mut v, 0x137 + n * 3, b[0x1F8 + n * 2] as usize);
            n += 1;
        }
        v[0x131] = n as u8;
    }
    Ok(Arc::new(v))
}

impl Song {
    pub fn blank() -> Self {
        let mut head = [0u8; 192];
        head[..4].copy_from_slice(b"IMPM");
        head[30] = 4;
        head[31] = 16;
        put16(&mut head, 40, 0x214);
        put16(&mut head, 42, 0x214);
        put16(&mut head, 44, 9);
        head[48..53].copy_from_slice(&[128, 48, 6, 125, 128]);
        head[64..128].fill(32);
        head[128..192].fill(64);
        Self {
            file: "UNTITLED.IT".into(),
            warning: None,
            head,
            orders: vec![0],
            instruments: vec![],
            samples: vec![],
            patterns: vec![Arc::new(vec![[Cell::default(); 64]; 64])],
            message: Default::default(),
            midi: Default::default(),
        }
    }
    pub fn title(&self) -> String {
        name(&self.head[4..30])
    }
    pub fn flags(&self) -> usize {
        word(&self.head, 44)
    }
    pub fn instrument_mode(&self) -> bool {
        self.flags() & 4 != 0
    }
    pub fn speed(&self) -> u8 {
        self.head[50].max(1)
    }
    pub fn tempo(&self) -> u8 {
        self.head[51].max(31)
    }
    /// Rows per beat, from the minor row highlight.
    pub fn beat(&self) -> usize {
        if self.head[30] == 0 {
            4
        } else {
            self.head[30] as usize
        }
    }
    pub fn muted(&self) -> u64 {
        (0..64).fold(0, |m, i| m | ((self.head[64 + i] as u64 >> 7) << i))
    }
    pub fn set_muted(&mut self, mask: u64) {
        for i in 0..64 {
            self.head[64 + i] = self.head[64 + i] & 127 | ((mask >> i & 1) << 7) as u8;
        }
    }
    pub fn sample_name(&self, number: usize) -> String {
        number
            .checked_sub(1)
            .and_then(|i| self.samples.get(i))
            .map(|s| name(&s.head[20..46]))
            .unwrap_or_default()
    }
    pub fn instrument_name(&self, number: usize) -> String {
        number
            .checked_sub(1)
            .and_then(|i| self.instruments.get(i))
            .map(|v| name(&v[0x20..0x3A]))
            .unwrap_or_default()
    }
    pub fn rows(&self, pattern: usize) -> usize {
        self.patterns.get(pattern).map_or(64, |p| p.len())
    }
    pub fn cell(&self, pattern: usize, row: usize, channel: usize) -> Cell {
        self.patterns
            .get(pattern)
            .and_then(|p| p.get(row))
            .map_or_else(Cell::default, |r| r[channel])
    }
    pub fn pattern_mut(&mut self, index: usize) -> &mut Pattern {
        while self.patterns.len() <= index.min(199) {
            self.patterns
                .push(Arc::new(vec![[Cell::default(); 64]; 64]));
        }
        Arc::make_mut(&mut self.patterns[index.min(199)])
    }
    pub fn sample_mut(&mut self, index: usize) -> &mut Sample {
        while self.samples.len() <= index.min(98) {
            self.samples.push(Sample::default());
        }
        &mut self.samples[index.min(98)]
    }
    pub fn instrument_mut(&mut self, index: usize) -> &mut [u8; 554] {
        while self.instruments.len() <= index.min(98) {
            self.instruments.push(blank_instrument());
        }
        Arc::make_mut(&mut self.instruments[index.min(98)])
    }
    /// Whether both would save the same. Untouched parts compare by pointer.
    pub fn same(&self, other: &Self) -> bool {
        self.head == other.head
            && self.orders == other.orders
            && self.message == other.message
            && self.midi == other.midi
            && self.patterns == other.patterns
            && self.instruments == other.instruments
            && self.samples.len() == other.samples.len()
            && self
                .samples
                .iter()
                .zip(&other.samples)
                .all(|(a, b)| a.head == b.head && a.pcm == b.pcm)
    }
    /// Renumber every use of a sample or instrument.
    pub fn renumber(&mut self, samples: bool, f: impl Fn(u8) -> u8) {
        if samples {
            for v in &mut self.instruments {
                if (0..120).any(|i| f(v[0x41 + i * 2]) != v[0x41 + i * 2]) {
                    let v = Arc::make_mut(v);
                    for i in 0..120 {
                        v[0x41 + i * 2] = f(v[0x41 + i * 2]);
                    }
                }
            }
        }
        if samples != self.instrument_mode() {
            for p in &mut self.patterns {
                if p.iter().flatten().any(|c| f(c.instrument) != c.instrument) {
                    for c in Arc::make_mut(p).iter_mut().flatten() {
                        c.instrument = f(c.instrument);
                    }
                }
            }
        }
    }
    pub fn playable(&self) -> bool {
        self.orders
            .iter()
            .take_while(|&&v| v != 255)
            .any(|&v| v < 200)
    }
    pub fn read(path: &Path) -> Result<Self> {
        Self::parse(
            &read_file(path)?,
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
        )
    }
    pub fn parse(b: &[u8], file: String) -> Result<Self> {
        if b.len() > LIMIT + PCM_LIMIT {
            return Err("File too large");
        }
        if b.len() < 192 || &b[..4] != b"IMPM" {
            return Err("Expected an Impulse Tracker (.IT) module");
        }
        let (n, ins, smp, pat) = (word(b, 32), word(b, 34), word(b, 36), word(b, 38));
        if n > 257 || ins > 100 || smp > 100 || pat > 200 {
            return Err("Unsupported IT module dimensions");
        }
        let table = 192 + n;
        let mut extra = table + 4 * (ins + smp + pat);
        if b.len() < extra {
            return Err(BAD);
        }
        let mut orders = b[192..table].to_vec();
        for v in &mut orders {
            if (200..254).contains(v) {
                *v = 255
            }
        }
        while orders.last() == Some(&255) {
            orders.pop();
        }
        orders.truncate(256);
        let ptr = |i| long(b, table + 4 * i);
        let old = word(b, 42) < 0x200;
        let mut instruments = vec![];
        for i in 0..ins {
            let p = ptr(i);
            instruments.push(if p == 0 {
                blank_instrument()
            } else {
                instrument(b.get(p..(p + 554).min(b.len())).ok_or(BAD)?, old)?
            });
        }

        let mut samples = vec![];
        let mut total = 0;
        let mut warning = None;
        let mut missing = 0;
        // An interrupted IT save can leave the offsets calculated for PCM
        // even though the actual sample data is a sequence of packed blocks.
        // Only recover a contiguous run with exactly that offset progression.
        let mut pcm_pos = None;
        let mut packed_pos = None;
        let mut recover = false;
        for i in 0..smp {
            let p = ptr(ins + i);
            if p == 0 {
                samples.push(Sample::default());
                continue;
            }
            let mut h: [u8; 80] = b.get(p..p + 80).ok_or(BAD)?.try_into().unwrap();
            if &h[..4] != b"IMPS" {
                return Err(BAD);
            }
            let fl = h[18];
            let len = long(&h, 48);
            if fl & 1 == 0 || len == 0 {
                h[18] &= !1;
                samples.push(Sample::header_only(h));
                continue;
            }
            let channels = if fl & 4 != 0 { 2 } else { 1 };
            let size = len * if fl & 2 != 0 { 2 } else { 1 };
            total += size * channels;
            if total > PCM_LIMIT {
                return Err("Sample data too large");
            }
            if sample::repair_loops(&mut h) {
                warning = Some(format!(
                    "Sample {:02}: adjusted invalid loop in memory",
                    i + 1
                ));
            }
            let mut pos = long(&h, 72);
            if pos == 0 {
                return Err(BAD);
            }
            if fl & 8 != 0
                && pcm_pos == Some(pos)
                && packed_pos != Some(pos)
                && (recover
                    || (0..smp).any(|j| {
                        let a = ptr(ins + j);
                        a != 0 && a + 80 <= b.len() && long(b, a + 72) > b.len()
                    }))
            {
                recover = true;
                pcm_pos = Some(pos + size * channels);
                pos = packed_pos.ok_or(BAD)?;
                if pos == b.len() {
                    missing += 1;
                    h[18] &= !1;
                    put32(&mut h, 48, 0);
                    samples.push(Sample::header_only(h));
                    continue;
                }
                warning = Some("Rebuilt compressed sample offsets in memory".into());
            } else {
                pcm_pos = Some(pos + size * channels);
            }
            let start = pos;
            if fl & 8 == 0 {
                pos += size * channels;
                if pos > b.len() {
                    return Err(BAD);
                }
            } else {
                for _ in 0..channels * size.div_ceil(32768) {
                    if pos + 2 > b.len() {
                        return Err(BAD);
                    }
                    let bytes = word(b, pos);
                    pos += 2 + bytes;
                    if bytes == 0 || pos > b.len() {
                        return Err(BAD);
                    }
                }
            }
            packed_pos = Some(pos);
            match Sample::decode(h, &b[start..pos]) {
                Some(s) => samples.push(s),
                None => {
                    warning = Some(format!(
                        "Sample {:02} uses an unsupported encoding and is silent",
                        i + 1
                    ));
                    h[18] &= !1;
                    samples.push(Sample::header_only(h));
                }
            }
        }
        if missing > 0 {
            warning = Some(format!(
                "Partial recovery: {missing} missing samples are silent"
            ));
        }
        let patterns = (0..pat)
            .map(|i| pattern(b, ptr(ins + smp + i)).map(Arc::new))
            .collect::<Result<_>>()?;

        let special = word(b, 46);
        if special & 2 != 0 && extra + 2 <= b.len() {
            extra += 2 + word(b, extra) * 8;
        }
        let midi = if special & 8 != 0 {
            b.get(extra..extra + MIDI_SIZE).ok_or(BAD)?.to_vec()
        } else {
            vec![]
        };
        let mut message = vec![];
        if special & 1 != 0 {
            let (at, len) = (long(b, 56), word(b, 54).min(8000));
            if at != 0
                && let Some(text) = b.get(at..(at + len).min(b.len()))
            {
                message = text.iter().copied().take_while(|&v| v != 0).collect();
            }
        }
        if warning.is_none() && b.windows(4).any(|v| v == b"XTPM" || v == b"STPM") {
            warning = Some("OpenMPT extras in this file are ignored and not saved".into());
        }
        let mut head: [u8; 192] = b[..192].try_into().unwrap();
        head[48] = head[48].min(128);
        head[49] = head[49].min(128);
        head[52] = head[52].min(128);
        Ok(Self {
            file,
            warning,
            head,
            orders,
            instruments,
            samples,
            patterns,
            message: Arc::new(message),
            midi: Arc::new(midi),
        })
    }

    /// Build a complete module. `plain` leaves out compression for the replayer.
    pub fn save(&self, plain: bool) -> Result<Vec<u8>> {
        let mut out = self.head.to_vec();
        let mut orders = self.orders.clone();
        orders.truncate(256);
        orders.push(255);
        if orders.len() == 1 {
            orders.push(255)
        }
        put16(&mut out, 32, orders.len());
        put16(&mut out, 34, self.instruments.len());
        put16(&mut out, 36, self.samples.len());
        put16(&mut out, 38, self.patterns.len());
        if word(&out, 42) < 0x200 {
            put16(&mut out, 42, 0x200);
        }
        let mut special = word(&out, 46) & !0b1011;
        out.extend(&orders);
        let table = out.len();
        let (ins, smp) = (self.instruments.len(), self.samples.len());
        out.resize(table + 4 * (ins + smp + self.patterns.len()), 0);
        if self.midi.len() == MIDI_SIZE {
            special |= 8;
            out.extend(&*self.midi);
        }
        put16(&mut out, 54, 0);
        put32(&mut out, 56, 0);
        if !self.message.is_empty() {
            special |= 1;
            let at = out.len();
            put32(&mut out, 56, at);
            put16(&mut out, 54, self.message.len().min(MESSAGE_MAX) + 1);
            out.extend(&self.message[..self.message.len().min(MESSAGE_MAX)]);
            out.push(0);
        }
        put16(&mut out, 46, special);
        for (i, v) in self.instruments.iter().enumerate() {
            let at = out.len();
            put32(&mut out, table + 4 * i, at);
            out.extend(&v[..]);
        }
        let headers = out.len();
        for (i, s) in self.samples.iter().enumerate() {
            put32(&mut out, table + 4 * (ins + i), headers + 80 * i);
            out.extend(&s.head);
        }
        for (i, p) in self.patterns.iter().enumerate() {
            if p.len() == 64 && p.iter().flatten().all(Cell::is_empty) {
                continue;
            }
            let packed = pack(p);
            if packed.len() > 65535 {
                return Err("A pattern is too dense for the IT format");
            }
            let at = out.len();
            put32(&mut out, table + 4 * (ins + smp + i), at);
            let mut h = [0u8; 8];
            put16(&mut h, 0, packed.len());
            put16(&mut h, 2, p.len());
            out.extend(h);
            out.extend(packed);
        }
        for (i, s) in self.samples.iter().enumerate() {
            if !s.has_data() {
                continue;
            }
            let at = out.len();
            let h = headers + 80 * i;
            put32(&mut out, h + 72, at);
            let (flags, convert) = s.encode(plain, &mut out);
            out[h + 18] = flags;
            out[h + 46] = convert;
        }
        Ok(out)
    }
}

pub fn read_file(path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path).map_err(|_| "Cannot open file. Check access in Finder.")?;
    let mut data = Vec::new();
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Error reading file")?;
    if data.len() > LIMIT {
        return Err("File exceeds 64 MiB");
    }
    Ok(data)
}

/// A hidden name beside a file, for writing its new contents.
pub fn temporary(path: &Path, process: u32) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{process}.tmp"));
    path.with_file_name(name)
}
/// Replace a file without ever leaving a half-written one in its place.
pub fn write_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let temporary = temporary(path, std::process::id());
    let result = std::fs::write(&temporary, data).and_then(|_| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

impl Default for Sample {
    fn default() -> Self {
        let mut h = [0u8; 80];
        h[..4].copy_from_slice(b"IMPS");
        h[17] = 64;
        h[19] = 64;
        h[46] = 1;
        h[47] = 32;
        put32(&mut h, 60, 8363);
        Self::header_only(h)
    }
}
impl Sample {
    pub fn header_only(mut head: [u8; 80]) -> Self {
        if head[18] & 1 == 0 {
            put32(&mut head, 48, 0);
            head[18] &= !0b1110;
        }
        Self::with(head, Pcm::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_and_truncation() {
        let s = Song::parse(DEMO, "test".into()).unwrap();
        assert_eq!(
            (
                s.title().as_str(),
                s.instruments.len(),
                s.patterns.len(),
                s.tempo()
            ),
            ("Low Orbit", 0, 1, 120)
        );
        for n in [0, 100, 192, 205, 5000, DEMO.len() - 1] {
            assert!(Song::parse(&DEMO[..n], "".into()).is_err());
        }
        let mut data = DEMO.to_vec();
        data[192] = 254;
        assert!(!Song::parse(&data, "".into()).unwrap().playable());
    }
    #[test]
    fn packed_masks() {
        let mut b = vec![0, 7, 0, 2, 0, 0, 0, 0, 0, 129, 1, 60, 0, 129, 16, 0];
        let rows = pattern(&b, 1).unwrap();
        assert_eq!(rows[1][0].note, Some(60));
        b[9] = 193;
        assert!(pattern(&b, 1).is_err());
    }
    #[test]
    fn every_part_of_a_song_survives_saving() {
        let mut s = Song::parse(DEMO, "test".into()).unwrap();
        s.orders = vec![0, 254, 1, 255, 0];
        s.message = Arc::new(b"One\rTwo".to_vec());
        s.midi = Arc::new((0..MIDI_SIZE).map(|i| (i % 90) as u8 + 33).collect());
        put_name(&mut s.instrument_mut(1)[0x20..0x3A], "Lead");
        s.sample_mut(0).head[19] = 33;
        // Repeated, changing and absent fields exercise every pack mask.
        let p = s.pattern_mut(1);
        p.resize(200, [Cell::default(); 64]);
        for (r, row) in p.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                if (r * 7 + c) % 5 != 0 {
                    *cell = Cell {
                        note: (r % 3 != 0).then_some([60, 254, 255, 119][r / 9 % 4]),
                        instrument: (r / 4 % 3) as u8,
                        volume: (c % 2 != 0).then_some((r % 212) as u8),
                        effect: (r / 7 % 4) as u8,
                        param: (c / 9) as u8,
                    };
                }
            }
        }
        let saved = s.save(false).unwrap();
        let t = Song::parse(&saved, "test".into()).unwrap();
        assert_eq!(t.orders, s.orders);
        assert!(t.patterns == s.patterns);
        assert_eq!(t.message, s.message);
        assert_eq!(t.midi, s.midi);
        assert_eq!(t.instrument_name(2), "Lead");
        assert_eq!(t.samples[0].head[19], 33);
        assert_eq!(t.samples[0].pcm.left, s.samples[0].pcm.left);
        assert!(!t.samples[0].pcm.left.is_empty());
        assert_eq!(t.save(false).unwrap(), saved);
    }
    #[test]
    fn a_new_song_is_valid() {
        let s = Song::blank();
        let t = Song::parse(&s.save(false).unwrap(), "".into()).unwrap();
        assert!(t.playable());
        assert_eq!(t.rows(0), 64);
    }
    #[test]
    fn version_one_instruments_are_upgraded() {
        let mut b = [0u8; 554];
        b[..4].copy_from_slice(b"IMPI");
        b[0x11] = 1;
        b[0x18] = 20;
        b[0x1A] = 2;
        b[0x40] = 5;
        b[0x41] = 3;
        b[0x1F8..0x1FE].copy_from_slice(&[0, 64, 12, 0, 255, 255]);
        let v = instrument(&b, true).unwrap();
        assert_eq!((v[0x11], word(&v[..], 0x14), v[0x17]), (2, 40, 60));
        assert_eq!((v[0x130], v[0x131], v[0x136], v[0x13A]), (1, 2, 64, 12));
        assert_eq!((v[0x40], v[0x41]), (5, 3));
    }
    #[test]
    fn stale_offsets_and_invalid_loop_only_change_the_playback_copy() {
        // Three 16-frame PCM offsets, with only two packed samples present.
        let mut b = vec![0u8; 460];
        b[..4].copy_from_slice(b"IMPM");
        b[32] = 2;
        b[36] = 3;
        b[193] = 255;
        for i in 0..3 {
            let p = 206 + i * 80;
            put32(&mut b, 194 + i * 4, p);
            b[p..p + 4].copy_from_slice(b"IMPS");
            b[p + 18] = 9;
            b[p + 48] = 16;
            put32(&mut b, p + 72, 446 + 16 * i);
        }
        b[224] |= 16;
        b[262] = 20;
        b[446] = 5;
        b[453] = 5;
        let song = Song::parse(&b, "example.it".into()).unwrap();
        assert_eq!(long(&song.samples[0].head, 56), 16);
        assert!(song.samples[1].has_data());
        assert!(!song.samples[2].has_data());
        assert!(song.warning.is_some());
        // Revalidation by the audio worker must also succeed.
        assert!(Song::parse(&song.save(true).unwrap(), "example.it".into()).is_ok());
    }
}
