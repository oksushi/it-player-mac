// ITTECH.TXT: all offsets are little-endian, relative to the start of the file.
use std::{fs::File, io::Read, path::Path, sync::Arc};

pub const DEMO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/DEMO.IT"));
pub const LIMIT: usize = 64 * 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;
const BAD: &str = "Damaged or truncated IT file";

pub struct Song {
    pub data: Arc<[u8]>,
    pub file: String,
    pub warning: Option<String>,
    pub title: String,
    pub orders: Vec<u8>,
    pub samples: Vec<String>,
    pub instruments: usize,
    pub patterns: Vec<Vec<[Cell; 64]>>,
    pub speed: u8,
    pub tempo: u8,
    pub muted: u64,
}

#[derive(Default, Copy, Clone)]
pub struct Cell {
    pub note: Option<u8>,
    pub instrument: u8,
    pub effect: u8,
    pub param: u8,
}

fn word(b: &[u8], i: usize) -> usize {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap()) as usize
}
fn offset(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize
}
fn name(b: &[u8]) -> String {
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

fn pattern(b: &[u8], start: usize) -> Result<Vec<[Cell; 64]>> {
    let mut rows = 64;
    let mut packed = &[][..];
    if start != 0 {
        let header = b.get(start..start + 8).ok_or(BAD)?;
        rows = word(header, 2);
        if !(1..=200).contains(&rows) {
            return Err("Unsupported pattern length");
        }
        packed = b.get(start + 8..start + 8 + word(header, 0)).ok_or(BAD)?;
    }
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
                next()?;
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
            if m & 0x88 != 0 {
                row[i].effect = old.effect;
                row[i].param = old.param
            }
        }
    }
    Ok(result)
}

impl Song {
    pub fn read(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|_| "Cannot open file. Check access in Finder.")?;
        let mut data = Vec::new();
        file.take(LIMIT as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| "Error reading module")?;
        Self::parse(
            data.into(),
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
        )
    }
    pub fn parse(data: Arc<[u8]>, file: String) -> Result<Self> {
        let b = &*data;
        if b.len() > LIMIT {
            return Err("File exceeds 64 MiB");
        }
        if b.len() < 192 || &b[..4] != b"IMPM" {
            return Err("Expected an Impulse Tracker (.IT) module");
        }
        let (n, ins, smp, pat) = (word(b, 32), word(b, 34), word(b, 36), word(b, 38));
        if !(2..=257).contains(&n) || ins > 100 || smp > 100 || pat > 200 {
            return Err("Unsupported IT module dimensions");
        }
        let table = 192 + n;
        if b.len() < table + 4 * (ins + smp + pat) {
            return Err(BAD);
        }
        let orders: Vec<_> = b[192..table - 1]
            .iter()
            .copied()
            .take_while(|&v| v == 254 || v < 200)
            .collect();
        if !orders.iter().any(|&v| v < 200) {
            return Err("No playable orders");
        }
        let mut muted = 0;
        for (i, p) in b[64..128].iter().enumerate() {
            if p & 128 != 0 {
                muted |= 1u64 << i;
            }
        }
        let ptr = |i| offset(b, table + 4 * i);
        for i in 0..ins {
            let p = ptr(i);
            if p != 0 && (p + 547 > b.len() || &b[p..p + 4] != b"IMPI") {
                return Err(BAD);
            }
        }
        let mut samples = vec![String::new()];
        let mut total = 0;
        let mut patches = vec![];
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
                samples.push(String::new());
                continue;
            }
            let h = b.get(p..p + 80).ok_or(BAD)?;
            if &h[..4] != b"IMPS" {
                return Err(BAD);
            }
            samples.push(name(&h[20..46]));
            let fl = h[18];
            let len = offset(h, 48);
            if fl & 1 == 0 {
                continue;
            }
            if len == 0 {
                patches.push((p + 18, vec![0]));
                continue;
            }
            let mut flags = fl;
            let channels = if fl & 4 != 0 { 2 } else { 1 };
            let size = len * if fl & 2 != 0 { 2 } else { 1 };
            total += size * channels;
            if total > 128 * 1024 * 1024 {
                return Err("Sample data too large");
            }
            for (flag, idx) in [(16, 52), (32, 64)] {
                if fl & flag != 0
                    && (offset(h, idx) >= offset(h, idx + 4) || offset(h, idx + 4) > len)
                {
                    if offset(h, idx) >= len || offset(h, idx) >= offset(h, idx + 4) {
                        flags &= !flag;
                    } else {
                        patches.push((p + idx + 4, (len as u32).to_le_bytes().to_vec()));
                    }
                    warning = Some(format!(
                        "Sample {:02}: adjusted invalid loop in memory",
                        i + 1
                    ));
                }
            }
            let mut pos = offset(h, 72);
            if pos == 0 {
                return Err(BAD);
            }
            if fl & 8 != 0
                && pcm_pos == Some(pos)
                && packed_pos != Some(pos)
                && (recover
                    || (0..smp).any(|j| {
                        let a = ptr(ins + j);
                        a != 0 && a + 80 <= b.len() && offset(b, a + 72) > b.len()
                    }))
            {
                recover = true;
                pcm_pos = Some(pos + size * channels);
                pos = packed_pos.ok_or(BAD)?;
                if pos == b.len() {
                    missing += 1;
                    patches.push((p + 18, vec![0]));
                    patches.push((p + 48, vec![0; 4]));
                    continue;
                }
                patches.push((p + 72, (pos as u32).to_le_bytes().to_vec()));
                warning = Some("Rebuilt compressed sample offsets in memory".into());
            } else {
                pcm_pos = Some(pos + size * channels);
            }
            if flags != fl {
                patches.push((p + 18, vec![flags]));
            }
            if fl & 8 == 0 {
                if pos + size * channels > b.len() {
                    return Err(BAD);
                }
                pos += size * channels;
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
        }
        if missing > 0 {
            warning = Some(format!(
                "Partial recovery: {missing} missing samples are silent"
            ));
        }
        let patterns = (0..pat)
            .map(|i| pattern(b, ptr(ins + smp + i)))
            .collect::<Result<_>>()?;
        let mut song = Self {
            file,
            warning,
            title: name(&b[4..30]),
            orders,
            samples,
            instruments: ins,
            patterns,
            speed: b[50],
            tempo: b[51].max(31),
            muted,
            data,
        };
        for (p, bytes) in patches {
            Arc::make_mut(&mut song.data)[p..p + bytes.len()].copy_from_slice(&bytes);
        }
        Ok(song)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn demo_and_truncation() {
        let s = Song::parse(DEMO.into(), "test".into()).unwrap();
        assert_eq!(
            (s.title.as_str(), s.instruments, s.patterns.len(), s.tempo),
            ("Low Orbit", 0, 1, 120)
        );
        for n in [0, 100, 192, 205, 5000, DEMO.len() - 1] {
            assert!(Song::parse(DEMO[..n].into(), "".into()).is_err());
        }
        let mut data = DEMO.to_vec();
        data[192] = 254;
        assert!(Song::parse(data.into(), "".into()).is_err());
    }
    #[test]
    fn packed_masks() {
        let mut b = vec![0, 7, 0, 2, 0, 0, 0, 0, 0, 129, 1, 60, 0, 129, 16, 0];
        let rows = pattern(&b, 1).unwrap();
        assert_eq!(rows[1][0].note, Some(60));
        b[9] = 193;
        assert!(pattern(&b, 1).is_err());
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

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
            b[194 + i * 4..198 + i * 4].copy_from_slice(&(p as u32).to_le_bytes());
            b[p..p + 4].copy_from_slice(b"IMPS");
            b[p + 18] = 9;
            b[p + 48] = 16;
            b[p + 72..p + 76].copy_from_slice(&((446 + 16 * i) as u32).to_le_bytes());
        }
        b[224] |= 16;
        b[262] = 20;
        b[446] = 5;
        b[453] = 5;
        let original: Arc<[u8]> = b.into();
        let song = Song::parse(original.clone(), "example.it".into()).unwrap();
        assert_eq!(offset(&song.data, 262), 16);
        assert_eq!(offset(&song.data, 358), 453);
        assert_eq!(song.data[384], 0);
        assert!(song.warning.is_some());
        assert_eq!(offset(&original, 262), 20);
        assert_eq!(offset(&original, 358), 462);
        assert_eq!(original[384], 9);
        // Revalidation by the audio worker must also succeed.
        assert!(Song::parse(song.data, "example.it".into()).is_ok());
    }
}
