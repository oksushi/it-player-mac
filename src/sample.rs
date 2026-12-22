// Sample data, IT214/215 decompression, WAV/AIFF/ITS/ITI files and the
// destructive edits from the sample list. PCM is always held as 16-bit;
// 8-bit samples use the top byte, so converting back is exact.
use crate::song::{Instrument, PCM_LIMIT, Result, instrument, long, put_name, put16, put32, word};
use std::sync::Arc;

#[derive(Default, Clone, PartialEq, Eq)]
pub struct Pcm {
    pub left: Vec<i16>,
    pub right: Option<Vec<i16>>,
}
#[derive(Clone)]
pub struct Sample {
    pub head: [u8; 80],
    pub pcm: Arc<Pcm>,
    /// Original data for a byte-exact save, until the audio is edited.
    packed: Option<Arc<Packed>>,
}
struct Packed {
    bytes: Vec<u8>,
    convert: u8,
}

/// Unpack one channel. Missing bits read as zero, as with a short file.
fn decompress(data: &[u8], frames: usize, wide: bool, double: bool) -> Vec<i16> {
    let bits = if wide { 16u32 } else { 8 };
    let (block, extra) = if wide { (0x4000, 4) } else { (0x8000, 3) };
    let mut out = Vec::with_capacity(frames);
    let mut pos = 0;
    while out.len() < frames && pos + 2 <= data.len() {
        let end = (pos + 2 + word(data, pos)).min(data.len());
        let src = &data[pos + 2..end];
        pos = end;
        let stop = (out.len() + block).min(frames);
        let mut at = 0usize;
        let mut take = |n: u32| {
            let mut v = 0u32;
            for k in 0..n {
                let byte = src.get(at / 8).copied().unwrap_or(0);
                v |= ((byte >> (at % 8)) as u32 & 1) << k;
                at += 1;
            }
            v
        };
        let mut width = bits + 1;
        let (mut first, mut second) = (0i32, 0i32);
        while out.len() < stop {
            let v = take(width);
            let change = if width < 7 {
                (v == 1 << (width - 1)).then(|| take(extra) + 1)
            } else if width <= bits {
                let border = (((1u32 << bits) - 1) >> (bits + 1 - width)) - bits / 2;
                (v > border && v <= border + bits).then(|| v - border)
            } else {
                (v >> bits & 1 != 0).then(|| (v + 1) & 255)
            };
            if let Some(n) = change {
                width = if width <= bits && n >= width {
                    n + 1
                } else {
                    n
                };
                if width == 0 || width > bits + 1 {
                    break;
                }
                continue;
            }
            let shift = 32 - width.min(bits);
            first = first.wrapping_add(((v << shift) as i32) >> shift);
            second = second.wrapping_add(first);
            let v = if double { second } else { first };
            out.push(if wide { v as i16 } else { (v as i16) << 8 });
        }
        out.resize(stop, 0);
    }
    out.resize(frames, 0);
    out
}

/// Turn off impossible loops and clamp ends that overrun the data.
pub fn repair_loops(h: &mut [u8; 80]) -> bool {
    let len = long(h, 48);
    let mut changed = false;
    for (flag, at) in [(16, 52), (32, 64)] {
        if h[18] & flag == 0 {
            continue;
        }
        let (start, end) = (long(h, at), long(h, at + 4));
        if start >= end || start >= len {
            h[18] &= !flag;
            changed = true;
        } else if end > len {
            put32(h, at + 4, len);
            changed = true;
        }
    }
    changed
}

impl Sample {
    pub fn with(mut head: [u8; 80], pcm: Pcm) -> Self {
        if pcm.left.is_empty() {
            head[18] &= !1;
        } else {
            head[18] |= 1;
            put32(&mut head, 48, pcm.left.len());
        }
        head[18] = head[18] & !(4 | 8) | if pcm.right.is_some() { 4 } else { 0 };
        head[46] = 1;
        Self {
            head,
            pcm: Arc::new(pcm),
            packed: None,
        }
    }
    pub fn has_data(&self) -> bool {
        !self.pcm.left.is_empty()
    }
    pub fn wide(&self) -> bool {
        self.head[18] & 2 != 0
    }
    pub fn decode(head: [u8; 80], b: &[u8]) -> Option<Self> {
        let (flags, convert, frames) = (head[18], head[46], long(&head, 48));
        if convert & 0b1111_1000 != 0 || (convert & 2 != 0 && flags & 8 != 0) {
            return None;
        }
        let wide = flags & 2 != 0;
        let channels = if flags & 4 != 0 { 2 } else { 1 };
        let mut pos = 0;
        let mut out = vec![];
        for _ in 0..channels {
            let mut pcm = if flags & 8 != 0 {
                let blocks = frames.div_ceil(if wide { 0x4000 } else { 0x8000 });
                let start = pos;
                for _ in 0..blocks {
                    if pos + 2 <= b.len() {
                        pos += 2 + word(b, pos);
                    }
                }
                decompress(
                    &b[start.min(b.len())..pos.min(b.len())],
                    frames,
                    wide,
                    convert & 4 != 0,
                )
            } else {
                let size = frames * if wide { 2 } else { 1 };
                let raw = b.get(pos..pos + size)?;
                pos += size;
                let mut v: Vec<i16> = if wide {
                    let read = if convert & 2 != 0 {
                        i16::from_be_bytes
                    } else {
                        i16::from_le_bytes
                    };
                    raw.as_chunks::<2>().0.iter().map(|&p| read(p)).collect()
                } else {
                    raw.iter().map(|&v| i16::from_le_bytes([0, v])).collect()
                };
                if convert & 4 != 0 {
                    let mut sum = 0i16;
                    for x in &mut v {
                        sum = sum.wrapping_add(*x);
                        *x = sum;
                    }
                }
                v
            };
            if convert & 1 == 0 {
                for v in &mut pcm {
                    *v ^= i16::MIN
                }
            }
            out.push(pcm);
        }
        let right = (channels == 2).then(|| out.pop().unwrap());
        let mut s = Self::with(
            head,
            Pcm {
                left: out.pop().unwrap(),
                right,
            },
        );
        if flags & 8 != 0 {
            s.packed = Some(Arc::new(Packed {
                bytes: b.to_vec(),
                convert,
            }));
        }
        Some(s)
    }
    /// Append file data, returning the header's flags and conversion bytes.
    pub fn encode(&self, plain: bool, out: &mut Vec<u8>) -> (u8, u8) {
        if !plain && let Some(p) = &self.packed {
            out.extend(&p.bytes);
            return (self.head[18] | 8, p.convert);
        }
        for side in [Some(&self.pcm.left), self.pcm.right.as_ref()]
            .into_iter()
            .flatten()
        {
            if self.wide() {
                out.extend(side.iter().flat_map(|v| v.to_le_bytes()));
            } else {
                out.extend(side.iter().map(|v| (v >> 8) as u8));
            }
        }
        (self.head[18], 1)
    }
    /// The replayer's own memory layout: left channel with room for taps.
    pub fn engine_data(&self) -> Vec<u8> {
        let mut out = vec![0u8; 8];
        if self.wide() {
            out.extend(self.pcm.left.iter().flat_map(|v| v.to_le_bytes()));
        } else {
            out.extend(self.pcm.left.iter().map(|v| (v >> 8) as u8));
        }
        out.resize(out.len() + 8, 0);
        out
    }

    // Edits. Each one rebuilds the header length and drops the packed copy.
    fn replace(&mut self, pcm: Pcm) {
        *self = Self::with(self.head, pcm);
        repair_loops(&mut self.head);
    }
    fn map(&mut self, f: impl Fn(&[i16]) -> Vec<i16>) {
        self.replace(Pcm {
            left: f(&self.pcm.left),
            right: self.pcm.right.as_deref().map(&f),
        });
    }
    fn quantize(v: i32, wide: bool) -> i16 {
        let v = v.clamp(-32768, 32767);
        if wide {
            v as i16
        } else {
            ((v + 128).min(32767) & !255) as i16
        }
    }
    pub fn toggle_sign(&mut self) {
        self.map(|v| v.iter().map(|x| x ^ i16::MIN).collect());
    }
    pub fn invert(&mut self) {
        self.map(|v| v.iter().map(|x| !x).collect());
        if !self.wide() {
            // Keep the unused low byte clear.
            self.map(|v| v.iter().map(|x| x & !255).collect());
        }
    }
    pub fn set_wide(&mut self, wide: bool) {
        self.head[18] = self.head[18] & !2 | if wide { 2 } else { 0 };
        self.map(|v| v.iter().map(|&x| Self::quantize(x as i32, wide)).collect());
    }
    pub fn reverse(&mut self) {
        let len = self.pcm.left.len();
        self.map(|v| v.iter().rev().copied().collect());
        for (flag, at) in [(16, 52), (32, 64)] {
            if self.head[18] & flag != 0 {
                let (start, end) = (long(&self.head, at), long(&self.head, at + 4));
                put32(&mut self.head, at, len - end);
                put32(&mut self.head, at + 4, len - start);
            }
        }
    }
    pub fn centre(&mut self) {
        let wide = self.wide();
        self.map(|v| {
            let mean = v.iter().map(|&x| x as i64).sum::<i64>() / v.len().max(1) as i64;
            v.iter()
                .map(|&x| Self::quantize(x as i32 - mean as i32, wide))
                .collect()
        });
    }
    pub fn peak(&self) -> i32 {
        self.pcm
            .left
            .iter()
            .chain(self.pcm.right.iter().flatten())
            .map(|&v| (v as i32).abs())
            .max()
            .unwrap_or(0)
    }
    pub fn amplify(&mut self, percent: usize) {
        let wide = self.wide();
        self.map(|v| {
            v.iter()
                .map(|&x| Self::quantize((x as i64 * percent as i64 / 100) as i32, wide))
                .collect()
        });
    }
    pub fn cut_before_loop(&mut self) -> bool {
        let starts = [(16, 52), (32, 64)].map(|(flag, at)| {
            if self.head[18] & flag != 0 {
                long(&self.head, at)
            } else {
                usize::MAX
            }
        });
        let cut = starts[0].min(starts[1]);
        if cut == usize::MAX || cut == 0 {
            return false;
        }
        for at in [52, 56, 64, 68] {
            let v = long(&self.head, at).saturating_sub(cut);
            put32(&mut self.head, at, v);
        }
        self.map(|v| v[cut..].to_vec());
        true
    }
    pub fn cut_after_loop(&mut self) -> bool {
        let end = [(16, 56), (32, 68)]
            .map(|(flag, at)| {
                if self.head[18] & flag != 0 {
                    long(&self.head, at)
                } else {
                    0
                }
            })
            .into_iter()
            .max()
            .unwrap();
        if end == 0 || end >= self.pcm.left.len() {
            return false;
        }
        self.map(|v| v[..end].to_vec());
        true
    }
    pub fn resize(&mut self, len: usize, smooth: bool) {
        let old = self.pcm.left.len();
        let len = len.clamp(1, PCM_LIMIT / 4);
        if old == 0 || old == len {
            return;
        }
        let wide = self.wide();
        let scale = |v: usize| (v as u128 * len as u128 / old as u128) as usize;
        for at in [52, 56, 64, 68] {
            let v = scale(long(&self.head, at).min(old));
            put32(&mut self.head, at, v);
        }
        let speed = scale(long(&self.head, 60)).clamp(1, 9_999_999);
        put32(&mut self.head, 60, speed);
        self.map(|v| {
            (0..len)
                .map(|i| {
                    let at = i as u128 * old as u128 * 65536 / len as u128;
                    let (k, part) = ((at >> 16) as usize, (at & 65535) as i64);
                    let a = v[k] as i64;
                    let b = v[(k + 1).min(old - 1)] as i64;
                    let mixed = if smooth {
                        a + (((b - a) * part) >> 16)
                    } else {
                        a
                    };
                    Self::quantize(mixed as i32, wide)
                })
                .collect()
        });
    }
}

fn finish(
    mut head: [u8; 80],
    name: &str,
    rate: usize,
    wide: bool,
    mut sides: Vec<Vec<i16>>,
) -> Result<Sample> {
    if sides.is_empty() || sides[0].is_empty() {
        return Err("The file contains no audio");
    }
    put_name(&mut head[20..46], name);
    head[18] |= if wide { 2 } else { 0 };
    put32(&mut head, 60, rate.clamp(1, 9_999_999));
    let right = (sides.len() > 1).then(|| sides.swap_remove(1));
    let mut s = Sample::with(
        head,
        Pcm {
            left: sides.swap_remove(0),
            right,
        },
    );
    repair_loops(&mut s.head);
    Ok(s)
}

type Convert = fn(&[u8]) -> i16;
/// Deinterleave the first two channels.
fn frames(data: &[u8], width: usize, channels: usize, convert: Convert) -> Vec<Vec<i16>> {
    (0..channels.min(2))
        .map(|c| {
            data.chunks_exact(width * channels)
                .map(|f| convert(&f[c * width..(c + 1) * width]))
                .collect()
        })
        .collect()
}
fn float(v: f64) -> i16 {
    (v * 32768.).clamp(-32768., 32767.) as i16
}

fn wav(b: &[u8], name: &str) -> Result<Sample> {
    const BAD: &str = "Damaged or unsupported WAV file";
    let mut head = Sample::default().head;
    let mut format = None;
    let mut data = None;
    let mut pos = 12;
    while pos + 8 <= b.len() {
        let size = long(b, pos + 4);
        let body = &b[pos + 8..(pos + 8 + size).min(b.len())];
        match &b[pos..pos + 4] {
            b"fmt " if body.len() >= 16 => {
                let mut code = word(body, 0);
                if code == 0xFFFE && body.len() >= 26 {
                    code = word(body, 24)
                }
                format = Some((code, word(body, 2), long(body, 4), word(body, 14)));
            }
            b"data" => data = Some(body),
            b"smpl" if body.len() >= 36 => {
                // The first loop plays on release, a second would be sustain.
                let count = long(body, 28).min(2);
                for (i, (flag, at)) in [(16, 52), (32, 64)].into_iter().take(count).enumerate() {
                    if let Some(l) = body.get(36 + i * 24..60 + i * 24) {
                        head[18] |= flag;
                        if long(l, 4) == 1 {
                            head[18] |= flag << 2;
                        }
                        put32(&mut head, at, long(l, 8));
                        put32(&mut head, at + 4, long(l, 12).saturating_add(1));
                    }
                }
            }
            _ => {}
        }
        pos = pos.saturating_add(8 + size + (size & 1));
    }
    let (code, channels, rate, bits) = format.ok_or(BAD)?;
    let data = data.ok_or(BAD)?;
    if channels == 0 {
        return Err(BAD);
    }
    let convert: Convert = match (code, bits) {
        (1, 8) => |v| ((v[0] ^ 128) as i8 as i16) << 8,
        (1, 16) => |v| i16::from_le_bytes([v[0], v[1]]),
        (1, 24) => |v| i16::from_le_bytes([v[1], v[2]]),
        (1, 32) => |v| i16::from_le_bytes([v[2], v[3]]),
        (3, 32) => |v| float(f32::from_le_bytes(v.try_into().unwrap()) as f64),
        (3, 64) => |v| float(f64::from_le_bytes(v.try_into().unwrap())),
        _ => return Err("Only PCM and floating-point WAV files are supported"),
    };
    finish(
        head,
        name,
        rate,
        bits > 8,
        frames(data, bits / 8, channels, convert),
    )
}

fn aiff(b: &[u8], name: &str) -> Result<Sample> {
    const BAD: &str = "Damaged or unsupported AIFF file";
    let be16 = |b: &[u8], i: usize| u16::from_be_bytes([b[i], b[i + 1]]) as usize;
    let be32 = |b: &[u8], i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as usize;
    let mut common = None;
    let mut data = None;
    let mut pos = 12;
    while pos + 8 <= b.len() {
        let size = be32(b, pos + 4);
        let body = &b[pos + 8..(pos + 8 + size).min(b.len())];
        match &b[pos..pos + 4] {
            b"COMM" if body.len() >= 18 => {
                let kind = if &b[8..12] == b"AIFC" {
                    body.get(18..22).ok_or(BAD)?
                } else {
                    b"NONE"
                };
                let shift = 16414 - be16(body, 8) as i32;
                let rate = be32(body, 10) as f64 * 0.5f64.powi(shift);
                common = Some((be16(body, 0), be16(body, 6), rate as usize, kind));
            }
            b"SSND" if body.len() >= 8 => data = body.get(8 + be32(body, 0)..),
            _ => {}
        }
        pos = pos.saturating_add(8 + size + (size & 1));
    }
    let (channels, bits, rate, kind) = common.ok_or(BAD)?;
    let data = data.ok_or(BAD)?;
    if channels == 0 {
        return Err(BAD);
    }
    let convert: Convert = match (kind, bits) {
        (b"NONE" | b"twos", 8) => |v| i16::from_be_bytes([v[0], 0]),
        (b"NONE" | b"twos", 16 | 24 | 32) => |v| i16::from_be_bytes([v[0], v[1]]),
        (b"sowt", 16) => |v| i16::from_le_bytes([v[0], v[1]]),
        (b"fl32" | b"FL32", _) => |v| float(f32::from_be_bytes(v.try_into().unwrap()) as f64),
        _ => return Err("This AIFF compression is not supported"),
    };
    let width = if kind.eq_ignore_ascii_case(b"fl32") {
        4
    } else {
        bits / 8
    };
    finish(
        Sample::default().head,
        name,
        rate,
        bits > 8,
        frames(data, width, channels, convert),
    )
}

fn its(b: &[u8], at: usize) -> Result<Sample> {
    let mut h: [u8; 80] = b
        .get(at..at + 80)
        .filter(|h| &h[..4] == b"IMPS")
        .ok_or("Damaged Impulse Tracker sample")?
        .try_into()
        .unwrap();
    let start = long(&h, 72);
    let size = long(&h, 48);
    if h[18] & 1 == 0 || size == 0 {
        h[18] &= !1;
        return Ok(Sample::header_only(h));
    }
    if size > PCM_LIMIT {
        return Err("Sample data too large");
    }
    repair_loops(&mut h);
    b.get(start..)
        .and_then(|data| {
            // Keep only this sample's own bytes for a later exact save.
            let sides = if h[18] & 4 != 0 { 2 } else { 1 };
            let bytes = size * if h[18] & 2 != 0 { 2 } else { 1 };
            let mut end = sides * bytes;
            if h[18] & 8 != 0 {
                end = 0;
                for _ in 0..sides * bytes.div_ceil(32768) {
                    end += 2 + word(data.get(end..end + 2)?, 0);
                }
            }
            Sample::decode(h, data.get(..end)?)
        })
        .ok_or("Unsupported or truncated sample data")
}

/// Import WAV, AIFF, ITS or raw signed 8-bit data.
pub fn import(b: &[u8], file: &str) -> Result<Sample> {
    let stem = file.rsplit_once('.').map_or(file, |v| v.0);
    let mut s = if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WAVE") {
        wav(b, stem)?
    } else if b.starts_with(b"FORM") && b.len() > 12 && matches!(&b[8..12], b"AIFF" | b"AIFC") {
        aiff(b, stem)?
    } else if b.starts_with(b"IMPS") {
        return its(b, 0);
    } else {
        return Err("Expected a WAV, AIFF or ITS sample");
    };
    put_dos_name(&mut s.head[4..16], file);
    Ok(s)
}
pub fn put_dos_name(b: &mut [u8], file: &str) {
    b.fill(0);
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
    let clean = |s: &str, n| {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .take(n)
            .collect::<String>()
            .to_ascii_uppercase()
    };
    let name = format!("{}.{}", clean(stem, 8), clean(ext, 3));
    b[..name.len()].copy_from_slice(name.as_bytes());
}

pub fn export_its(s: &Sample) -> Vec<u8> {
    let mut out = s.head.to_vec();
    let (flags, convert) = s.encode(true, &mut out);
    out[18] = flags;
    out[46] = convert;
    put32(&mut out, 72, 80);
    out
}

/// A stereo or mono PCM file, with IT's loops in a standard `smpl` chunk.
pub fn export_wav(s: &Sample) -> Vec<u8> {
    let rate = long(&s.head, 60);
    let bytes = if s.wide() { 2 } else { 1 };
    let channels = if s.pcm.right.is_some() { 2 } else { 1 };
    let mut data = vec![];
    for (i, &l) in s.pcm.left.iter().enumerate() {
        for v in [Some(l), s.pcm.right.as_ref().map(|r| r[i])]
            .into_iter()
            .flatten()
        {
            if s.wide() {
                data.extend(v.to_le_bytes())
            } else {
                data.push((v >> 8) as u8 ^ 128)
            }
        }
    }
    let mut loops = vec![];
    for (flag, at) in [(16, 52), (32, 64)] {
        if s.head[18] & flag != 0 {
            let mut l = [0u8; 24];
            put32(&mut l, 0, loops.len() / 24);
            put32(&mut l, 4, usize::from(s.head[18] & (flag << 2) != 0));
            put32(&mut l, 8, long(&s.head, at));
            put32(&mut l, 12, long(&s.head, at + 4).saturating_sub(1));
            loops.extend(l);
        }
    }
    let mut out = wav_header(rate, channels, bytes * 8, data.len());
    out.extend(&data);
    if data.len() % 2 != 0 {
        out.push(0)
    }
    let mut chunk = [0u8; 36];
    put32(&mut chunk, 8, 1_000_000_000 / rate.max(1));
    put32(&mut chunk, 12, 60);
    put32(&mut chunk, 28, loops.len() / 24);
    out.extend(b"smpl");
    out.extend((36 + loops.len() as u32).to_le_bytes());
    out.extend(chunk);
    out.extend(loops);
    let total = out.len() - 8;
    put32(&mut out, 4, total);
    out
}
pub fn wav_header(rate: usize, channels: usize, bits: usize, data: usize) -> Vec<u8> {
    let mut h = vec![0u8; 44];
    h[..4].copy_from_slice(b"RIFF");
    put32(&mut h, 4, 36 + data);
    h[8..16].copy_from_slice(b"WAVEfmt ");
    put32(&mut h, 16, 16);
    put16(&mut h, 20, 1);
    put16(&mut h, 22, channels);
    put32(&mut h, 24, rate);
    put32(&mut h, 28, rate * channels * bits / 8);
    put16(&mut h, 32, channels * bits / 8);
    put16(&mut h, 34, bits);
    h[36..40].copy_from_slice(b"data");
    put32(&mut h, 40, data);
    h
}

pub fn import_iti(b: &[u8]) -> Result<(Instrument, Vec<Sample>)> {
    if b.len() < 554 || !b.starts_with(b"IMPI") {
        return Err("Expected an Impulse Tracker instrument (.ITI)");
    }
    let mut v = instrument(&b[..554], word(b, 0x1C) < 0x200)?;
    let count = b[0x1E].min(99) as usize;
    let samples = (0..count)
        .map(|i| its(b, 554 + 80 * i))
        .collect::<Result<Vec<_>>>()?;
    // Note table entries past the bundled samples would point elsewhere.
    for i in 0..120 {
        if v[0x41 + i * 2] as usize > count {
            Arc::make_mut(&mut v)[0x41 + i * 2] = 0;
        }
    }
    Ok((v, samples))
}
pub fn export_iti(ins: &Instrument, samples: &[Sample]) -> Vec<u8> {
    let mut v = **ins;
    let mut used: Vec<u8> = vec![];
    for i in 0..120 {
        let n = v[0x41 + i * 2];
        if n == 0 || samples.get(n as usize - 1).is_none() {
            v[0x41 + i * 2] = 0;
            continue;
        }
        let at = used.iter().position(|&u| u == n).unwrap_or_else(|| {
            used.push(n);
            used.len() - 1
        });
        v[0x41 + i * 2] = at as u8 + 1;
    }
    put16(&mut v, 0x1C, 0x214);
    v[0x1E] = used.len() as u8;
    let mut out = v.to_vec();
    for &n in &used {
        out.extend(&samples[n as usize - 1].head);
    }
    for (i, &n) in used.iter().enumerate() {
        let h = 554 + i * 80;
        let at = out.len();
        put32(&mut out, h + 72, at);
        let (flags, convert) = samples[n as usize - 1].encode(true, &mut out);
        out[h + 18] = flags;
        out[h + 46] = convert;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(wide: bool, stereo: bool) -> Sample {
        let mut head = Sample::default().head;
        head[18] = if wide { 2 } else { 0 } | 16 | 64;
        put32(&mut head, 52, 10);
        put32(&mut head, 56, 90);
        put32(&mut head, 60, 22050);
        let left: Vec<i16> = (0..101).map(|i| (i * 512 - 25600) as i16).collect();
        let right = stereo.then(|| left.iter().rev().copied().collect());
        Sample::with(head, Pcm { left, right })
    }
    #[test]
    fn wav_its_and_iti_round_trip() {
        for (wide, stereo) in [(false, false), (false, true), (true, false), (true, true)] {
            let s = ramp(wide, stereo);
            for t in [
                import(&export_wav(&s), "ramp.wav").unwrap(),
                import(&export_its(&s), "ramp.its").unwrap(),
            ] {
                assert!(*t.pcm == *s.pcm);
                assert_eq!(t.head[18], s.head[18]);
                assert_eq!(t.head[48..64], s.head[48..64]);
            }
        }
        let mut v = *crate::song::blank_instrument();
        v[0x41] = 2;
        v[0x43] = 7;
        let all = [ramp(true, false), ramp(false, true)];
        let (ins, got) = import_iti(&export_iti(&Arc::new(v), &all)).unwrap();
        assert_eq!((ins[0x41], ins[0x43], got.len()), (1, 0, 1));
        assert!(*got[0].pcm == *all[1].pcm);
    }
    #[test]
    fn aiff_reads_big_endian_audio_and_rate() {
        let mut b = b"FORM\0\0\0\0AIFFCOMM\0\0\0\x12\0\x01\0\0\0\x02\0\x10".to_vec();
        b.extend([0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]);
        b.extend(b"SSND\0\0\0\x0C\0\0\0\0\0\0\0\0\x01\x02\xFF\xFE");
        let s = import(&b, "a.aif").unwrap();
        assert_eq!(s.pcm.left, [258, -2]);
        assert_eq!(long(&s.head, 60), 44100);
    }
    #[test]
    fn edits_keep_loops_and_length_consistent() {
        let mut s = ramp(true, true);
        s.reverse();
        assert_eq!((long(&s.head, 52), long(&s.head, 56)), (11, 91));
        assert!(s.cut_after_loop() && s.cut_before_loop());
        assert_eq!((s.pcm.left.len(), long(&s.head, 48)), (80, 80));
        assert_eq!((long(&s.head, 52), long(&s.head, 56)), (0, 80));
        s.resize(40, true);
        assert_eq!(s.pcm.right.as_ref().unwrap().len(), 40);
        assert_eq!((long(&s.head, 56), long(&s.head, 60)), (40, 11025));
        s.set_wide(false);
        assert!(s.pcm.left.iter().all(|v| v & 255 == 0));
        s.amplify(400);
        assert!(s.peak() <= 32768);
    }
    #[test]
    fn packed_blocks_match_a_hand_built_stream() {
        // 9-bit samples 5 and -2 (as 0xFE), then a width change to 8 bits.
        let mut bits: Vec<bool> = vec![];
        let mut put = |v: u32, n| bits.extend((0..n).map(|k| v >> k & 1 != 0));
        put(5, 9);
        put(0xFE, 9);
        put(0x107, 9);
        put(10, 8);
        let mut bytes = vec![0u8; bits.len().div_ceil(8)];
        for (i, b) in bits.iter().enumerate() {
            bytes[i / 8] |= u8::from(*b) << (i % 8)
        }
        let mut data = vec![bytes.len() as u8, 0];
        data.extend(bytes);
        let v = |double| -> Vec<i16> {
            decompress(&data, 3, false, double)
                .iter()
                .map(|v| v >> 8)
                .collect()
        };
        assert_eq!(v(false), [5, 3, 13]);
        assert_eq!(v(true), [5, 8, 21]);
    }
}
