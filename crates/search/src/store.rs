//! Index auf der Platte: einfaches Binärformat mit Kopf und Versionsnummer.
//! Geschrieben wird erst in eine `.tmp`-Datei, die dann umbenannt wird: ein Absturz beim Speichern
//! hinterlässt nie einen halben Index.

use crate::index::{Index, Node};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"FLINKIDX";
const VERSION: u32 = 1;
const NODE_BYTES: usize = 32;

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

/// Dateiname für den Index einer Wurzel, z. B. `C.idx` für `C:\`.
pub fn file_name(root: &Path) -> String {
    let s: String = root
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' })
        .collect();
    let s = s.trim_matches('_');
    if s.len() <= 40 {
        format!("{s}.idx")
    } else {
        // Lange Ordnerpfade (Tests): Ende behalten, Anfang kürzen.
        format!("{}.idx", &s[s.len() - 40..])
    }
}

pub fn save(ix: &Index, path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let f = std::fs::File::create(&tmp)?;
        let mut w = io::BufWriter::with_capacity(1 << 20, f);
        w.write_all(MAGIC)?;
        w.write_all(&VERSION.to_le_bytes())?;
        let root = ix.root().to_string_lossy();
        w.write_all(&(root.len() as u32).to_le_bytes())?;
        w.write_all(root.as_bytes())?;
        w.write_all(&(ix.nodes.len() as u64).to_le_bytes())?;
        w.write_all(&(ix.names.len() as u64).to_le_bytes())?;
        w.write_all(&(ix.keys.len() as u64).to_le_bytes())?;
        let mut buf = [0u8; NODE_BYTES];
        for n in &ix.nodes {
            buf[0..4].copy_from_slice(&n.parent.to_le_bytes());
            buf[4..8].copy_from_slice(&n.name_off.to_le_bytes());
            buf[8..12].copy_from_slice(&n.key_off.to_le_bytes());
            buf[12..14].copy_from_slice(&n.name_len.to_le_bytes());
            buf[14..16].copy_from_slice(&n.key_len.to_le_bytes());
            buf[16..20].copy_from_slice(&n.attrs.to_le_bytes());
            buf[20..24].copy_from_slice(&n.mtime.to_le_bytes());
            buf[24..32].copy_from_slice(&n.size.to_le_bytes());
            w.write_all(&buf)?;
        }
        w.write_all(ix.names.as_bytes())?;
        w.write_all(&ix.keys)?;
        w.write_all(&(ix.extra.len() as u32).to_le_bytes())?;
        for (dir, kids) in &ix.extra {
            w.write_all(&dir.to_le_bytes())?;
            w.write_all(&(kids.len() as u32).to_le_bytes())?;
            for k in kids {
                w.write_all(&k.to_le_bytes())?;
            }
        }
        w.write_all(MAGIC)?; // Endmarke: Datei ist vollständig
        w.flush()?;
        w.get_ref().sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let end = self.at.checked_add(n).ok_or_else(|| bad("Index zu groß"))?;
        let s = self.b.get(self.at..end).ok_or_else(|| bad("Index abgeschnitten"))?;
        self.at = end;
        Ok(s)
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap_or_default()))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap_or_default()))
    }
}

/// Lädt einen Index. Fehler bei falscher Version, abgeschnittener oder kaputter Datei.
pub fn load(path: &Path) -> io::Result<Index> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut bytes)?;
    let mut c = Cursor { b: &bytes, at: 0 };
    if c.take(8)? != MAGIC {
        return Err(bad("kein Flink-Index"));
    }
    if c.u32()? != VERSION {
        return Err(bad("alte Indexversion"));
    }
    let rl = c.u32()? as usize;
    let root = PathBuf::from(std::str::from_utf8(c.take(rl)?).map_err(|_| bad("Wurzel kaputt"))?);
    let n = c.u64()? as usize;
    let names_len = c.u64()? as usize;
    let keys_len = c.u64()? as usize;
    if n == 0 || n > u32::MAX as usize || n.saturating_mul(NODE_BYTES) > bytes.len() {
        return Err(bad("Eintragszahl unplausibel"));
    }
    let raw = c.take(n * NODE_BYTES)?;
    let mut nodes = Vec::with_capacity(n);
    for b in raw.as_chunks::<NODE_BYTES>().0 {
        let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        nodes.push(Node {
            parent: u32_at(0),
            name_off: u32_at(4),
            key_off: u32_at(8),
            name_len: u16_at(12),
            key_len: u16_at(14),
            attrs: u32_at(16),
            mtime: u32_at(20),
            size: u64::from_le_bytes(b[24..32].try_into().unwrap_or_default()),
        });
    }
    let names = String::from_utf8(c.take(names_len)?.to_vec()).map_err(|_| bad("Namen kaputt"))?;
    let keys = c.take(keys_len)?.to_vec();
    let extra_n = c.u32()? as usize;
    let mut extra = HashMap::with_capacity(extra_n.min(1 << 20));
    for _ in 0..extra_n {
        let dir = c.u32()?;
        let k = c.u32()? as usize;
        let mut v = Vec::with_capacity(k.min(1 << 20));
        for _ in 0..k {
            v.push(c.u32()?);
        }
        extra.insert(dir, v);
    }
    if c.take(8)? != MAGIC {
        return Err(bad("Index unvollständig"));
    }
    drop(bytes);
    // Plausibilität: Verweise im Rahmen, Schlüssel wachsen (sonst stimmt die Suche nicht).
    let ok = nodes.iter().enumerate().all(|(i, nd)| {
        (nd.name_off as usize + nd.name_len as usize) <= names.len()
            && names.is_char_boundary(nd.name_off as usize)
            && names.is_char_boundary(nd.name_off as usize + nd.name_len as usize)
            && (nd.key_off as usize + nd.key_len as usize) < keys.len()
            && (nd.parent == crate::index::NONE || (nd.parent as usize) < i)
    }) && nodes.windows(2).all(|w| w[0].key_off < w[1].key_off)
        && extra.iter().all(|(d, v)| (*d as usize) < n && v.iter().all(|&k| (k as usize) < n));
    if !ok {
        return Err(bad("Index inkonsistent"));
    }
    Ok(Index::from_parts(root, nodes, names, keys, extra))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;
    use flink_core::Listing;

    #[test]
    fn round_trip() {
        let t = TestDir::new("store");
        let mut ix = Index::new(Path::new("D:\\"));
        let mut l = Listing::new();
        l.push("Ordner", 0x10, 0, 133_000_000_000_000_000);
        l.push("Grüße.txt", 0x20, 42, 133_000_000_000_000_000);
        let r = ix.append_listing(0, &l);
        ix.add_child(r.start, "neu.pdf", 0, 7, 99);
        ix.kill(r.start + 1);
        let p = t.path().join(file_name(ix.root()));
        assert!(p.ends_with("D.idx"));
        save(&ix, &p).unwrap();
        let back = load(&p).unwrap();
        assert_eq!(back.root(), ix.root());
        assert_eq!(back.nodes, ix.nodes);
        assert_eq!(back.names, ix.names);
        assert_eq!(back.keys, ix.keys);
        assert_eq!(back.extra, ix.extra);
        assert_eq!(back.live_len(), 2);
        assert_eq!(back.lookup("ordner\\NEU.pdf").map(|i| back.size(i)), Some(7));
        // Kaputte und abgeschnittene Dateien werden abgelehnt.
        let bytes = std::fs::read(&p).unwrap();
        std::fs::write(&p, &bytes[..bytes.len() - 3]).unwrap();
        assert!(load(&p).is_err());
        // Ein Kreis bei den Eltern würde die Suche nie enden lassen
        let mut kreis = Index::new(Path::new("D:\\"));
        kreis.append_listing(0, &l);
        kreis.nodes[1].parent = 2;
        kreis.nodes[2].parent = 1;
        save(&kreis, &p).unwrap();
        assert!(load(&p).is_err());
        std::fs::write(&p, b"FLINKIDX\x09\x00\x00\x00").unwrap();
        assert!(load(&p).is_err());
    }
}
