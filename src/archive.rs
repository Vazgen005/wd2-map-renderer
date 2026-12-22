use anyhow::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
#[derive(Debug, Serialize, Deserialize)]
pub struct Entry {
    pub archive: String,
    pub id: u64,
    pub name: String,
    pub offset: u64,
    pub size: u32,
    pub decoded: u32,
    pub codec: u32,
}
pub fn hash(s: &str) -> u64 {
    let h = s
        .to_lowercase()
        .replace('/', "\\")
        .encode_utf16()
        .fold(0xcbf29ce484222325u64, |a, b| {
            a.wrapping_mul(0x100000001b3) ^ b as u64
        });
    h & 0x1fffffffffffffff | 0xa000000000000000
}
pub fn u(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
pub fn parse(
    b: &[u8],
    archive: &str,
    len: u64,
    names: &HashMap<u64, String>,
) -> Result<Vec<Entry>> {
    ensure!(
        b.len() >= 32
            && u(b, 0) == 0x46415435
            && u(b, 4) == 11
            && matches!(u(b, 8), 0x460601 | 0x460000),
        "unsupported FAT"
    );
    let i = 24 + 16 * u(b, 20) as usize;
    ensure!(i + 8 <= b.len());
    let end = i + 4 + 20 * u(b, i) as usize;
    ensure!(end + 4 <= b.len(), "bad count");
    ensure!(
        end + 4 == b.len() && u(b, end) == 0,
        "unsupported localization table"
    );
    b[i + 4..end]
        .as_chunks::<20>()
        .0
        .iter()
        .map(|r| {
            let id = u64::from_le_bytes(r[..8].try_into()?);
            let size = u(r, 8) & 0x3fffffff;
            let offset = (u(r, 12) as u64) * 4 + (u(r, 8) >> 30) as u64;
            let decoded = u(r, 16) >> 2;
            let codec = u(r, 16) & 3;
            ensure!(
                offset + size as u64 <= len && codec <= 2 && (codec != 0 || decoded == 0),
                "bad entry {id:x}"
            );
            Ok(Entry {
                archive: archive.into(),
                id,
                name: names.get(&id).cloned().unwrap_or_default(),
                offset,
                size,
                decoded,
                codec,
            })
        })
        .collect()
}
pub fn index(root: &Path) -> Result<Vec<Entry>> {
    let mut names = HashMap::new();
    for kind in [
        "terrain",
        "roads",
        "water",
        "borders_00",
        "borders_01",
        "borders_02",
        "borders_03",
    ] {
        let s = format!("graphics\\ingamemap\\san_francisco\\sanfrancisco_ingamemap_{kind}.xbg");
        names.insert(hash(&s), s);
    }
    for f in walkdir::WalkDir::new("temporary/names")
        .into_iter()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|s| s == "filelist"))
    {
        for s in fs::read_to_string(f.path())?.lines() {
            names.insert(hash(s), s.to_string());
        }
    }
    let mut all = vec![];
    for f in walkdir::WalkDir::new(root.join("data_win64")).sort_by_file_name() {
        let f = f?;
        let p = f.path();
        if p.extension().is_some_and(|s| s == "fat") {
            ensure!(p.metadata()?.len() <= 128 << 20);
            // Archive priorities use slash-separated keys on every platform.
            let a = p.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
            all.extend(
                parse(
                    &fs::read(p)?,
                    &a,
                    p.with_extension("dat").metadata()?.len(),
                    &names,
                )
                .with_context(|| a.to_string())?,
            );
        }
    }
    Ok(all)
}
impl Entry {
    pub fn read(&self, root: &Path) -> Result<Vec<u8>> {
        ensure!(self.size.max(self.decoded) <= 256 << 20);
        let mut f = fs::File::open(root.join(&self.archive).with_extension("dat"))?;
        f.seek(SeekFrom::Start(self.offset))?;
        let mut b = vec![0; self.size as usize];
        f.read_exact(&mut b)?;
        if self.codec == 0 {
            return Ok(b);
        }
        ensure!(self.codec == 2, "unsupported codec {}", self.codec);
        decode(&b, self.decoded as usize)
    }
}
fn length(b: &[u8], i: &mut usize, mut n: usize) -> Result<usize> {
    if n == 15 {
        loop {
            let x = *b.get(*i).context("truncated length")?;
            *i += 1;
            n += x as usize;
            if x != 255 {
                break;
            }
        }
    }
    Ok(n)
}
pub(crate) fn decode(b: &[u8], size: usize) -> Result<Vec<u8>> {
    ensure!(size <= 256 << 20);
    let mut i = b
        .iter()
        .take(5)
        .position(|x| x & 128 == 0)
        .context("invalid LZ4LW prefix")?
        + 1;
    let mut v = Vec::with_capacity(size);
    while i < b.len() {
        if b.len() - i + v.len() >= size {
            v.extend_from_slice(&b[b.len() - (size - v.len())..]);
            break;
        }
        let t = b[i];
        i += 1;
        let l = length(b, &mut i, (t >> 4) as usize)?;
        ensure!(
            i + l <= b.len() && v.len() + l <= size,
            "bad literal at {i}"
        );
        v.extend_from_slice(&b[i..i + l]);
        i += l;
        if i == b.len() {
            break;
        }
        ensure!(i + 2 <= b.len());
        let mut d = b[i] as usize + 256 * b[i + 1] as usize;
        i += 2;
        if d >= 0xe000 {
            d += 8192 * (*b.get(i).context("missing long offset")? as usize);
            i += 1
        }
        let m = length(b, &mut i, (t & 15) as usize)? + 4;
        ensure!(
            d != 0 && d <= v.len() && v.len() + m <= size,
            "unsupported match at {i}"
        );
        for _ in 0..m {
            v.push(v[v.len() - d]);
        }
    }
    ensure!(v.len() == size, "decoded size mismatch");
    Ok(v)
}
