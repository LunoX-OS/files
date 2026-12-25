//! Der Index eines Laufwerks (oder eines Ordners): alle Einträge mit Verweis auf den Elternordner.
//!
//! Aufbau wie `flink_core::Listing`: Namen und gefaltete Schlüssel liegen hintereinander in zwei
//! großen Puffern, jeder Eintrag ist 32 Byte. Pfade entstehen erst bei Bedarf aus der Elternkette,
//! deshalb kostet das Umbenennen eines Ordners nur einen Eintrag.
//!
//! Invariante für die Suche: Schlüssel werden nur angehängt, nie verändert. `key_off` wächst also mit
//! der Eintragsnummer, und ein Treffer im Schlüsselpuffer lässt sich per Vorwärtslauf seinem Eintrag
//! zuordnen. Jeder Schlüssel endet mit einem Null-Byte, damit Treffer nie über zwei Namen reichen.

use flink_core::model::filetime_to_unix;
use flink_core::sort::fold_into;
use flink_core::Listing;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Kein Eintrag (Elternverweis der Wurzel).
pub const NONE: u32 = u32::MAX;
/// Eigenes Bit in `attrs`: Eintrag gelöscht. Windows nutzt das oberste Bit nicht.
pub(crate) const DEAD: u32 = 0x8000_0000;
const DIRECTORY: u32 = 0x10;
const REPARSE: u32 = 0x400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Node {
    pub parent: u32,
    pub name_off: u32,
    pub key_off: u32,
    pub name_len: u16,
    pub key_len: u16,
    /// `FILE_ATTRIBUTE_*` plus [`DEAD`].
    pub attrs: u32,
    /// Letzte Änderung in Unix-Sekunden (0 = unbekannt).
    pub mtime: u32,
    /// Datei: Größe in Bytes. Ordner: erstes Kind (untere 32 Bit) und Anzahl (obere 32 Bit)
    /// der beim Durchlaufen gefundenen Kinder; später hinzugekommene stehen in `extra`.
    pub size: u64,
}

impl Node {
    pub fn is_dir(&self) -> bool {
        self.attrs & DIRECTORY != 0
    }
    pub fn is_alive(&self) -> bool {
        self.attrs & DEAD == 0
    }
}

/// FILETIME → Unix-Sekunden für den Index (vor 1970 oder nach 2106 wird begrenzt).
pub(crate) fn mtime_of(filetime: u64) -> u32 {
    if filetime == 0 {
        return 0;
    }
    filetime_to_unix(filetime).clamp(0, u32::MAX as i64) as u32
}

/// Index über einen Wurzelordner.
#[derive(Clone, Debug)]
pub struct Index {
    root: PathBuf,
    pub(crate) nodes: Vec<Node>,
    pub(crate) names: String,
    /// Gefaltete Namen, je mit `\0` abgeschlossen.
    pub(crate) keys: Vec<u8>,
    /// Kinder, die nach dem Durchlaufen dazukamen (Live-Aktualisierung).
    pub(crate) extra: HashMap<u32, Vec<u32>>,
    pub(crate) dead: usize,
}

impl Index {
    /// Leerer Index mit nur der Wurzel (Eintrag 0).
    pub fn new(root: &Path) -> Index {
        let mut ix = Index {
            root: root.to_path_buf(),
            nodes: Vec::new(),
            names: String::new(),
            keys: Vec::new(),
            extra: HashMap::new(),
            dead: 0,
        };
        ix.push_raw(NONE, "", "", DIRECTORY, 0, 0);
        ix
    }

    pub(crate) fn from_parts(
        root: PathBuf,
        nodes: Vec<Node>,
        names: String,
        keys: Vec<u8>,
        extra: HashMap<u32, Vec<u32>>,
    ) -> Index {
        let dead = nodes.iter().filter(|n| !n.is_alive()).count();
        Index { root, nodes, names, keys, extra, dead }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Alle Einträge einschließlich gelöschter und der Wurzel.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.len() <= 1
    }

    /// Vorhandene Einträge ohne Wurzel.
    pub fn live_len(&self) -> usize {
        self.nodes.len() - self.dead - 1
    }

    /// Ungefährer Speicherbedarf in Bytes.
    pub fn memory_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node>()
            + self.names.capacity()
            + self.keys.capacity()
            + self.extra.values().map(|v| v.capacity() * 4 + 48).sum::<usize>()
    }

    /// Lohnt sich ein Neuaufbau, weil viele Einträge gelöscht sind?
    pub fn needs_compaction(&self) -> bool {
        self.dead > 100_000 && self.dead * 4 > self.nodes.len()
    }

    pub(crate) fn node(&self, i: u32) -> &Node {
        &self.nodes[i as usize]
    }

    pub fn name(&self, i: u32) -> &str {
        let n = &self.nodes[i as usize];
        &self.names[n.name_off as usize..n.name_off as usize + n.name_len as usize]
    }

    pub fn key(&self, i: u32) -> &str {
        let n = &self.nodes[i as usize];
        // Schlüssel stammen aus `fold_into` und sind gültiges UTF-8.
        std::str::from_utf8(&self.keys[n.key_off as usize..n.key_off as usize + n.key_len as usize])
            .unwrap_or("")
    }

    pub fn is_dir(&self, i: u32) -> bool {
        self.nodes[i as usize].is_dir()
    }

    pub fn is_alive(&self, i: u32) -> bool {
        self.nodes[i as usize].is_alive()
    }

    pub fn attrs(&self, i: u32) -> u32 {
        self.nodes[i as usize].attrs & !DEAD
    }

    /// Größe in Bytes (Ordner: 0).
    pub fn size(&self, i: u32) -> u64 {
        let n = &self.nodes[i as usize];
        if n.is_dir() {
            0
        } else {
            n.size
        }
    }

    /// Änderungszeit in Unix-Sekunden.
    pub fn mtime(&self, i: u32) -> i64 {
        self.nodes[i as usize].mtime as i64
    }

    pub fn parent(&self, i: u32) -> u32 {
        self.nodes[i as usize].parent
    }

    /// Voller Pfad eines Eintrags.
    pub fn path(&self, i: u32) -> PathBuf {
        let mut chain = Vec::with_capacity(16);
        let mut cur = i;
        while cur != 0 && cur != NONE {
            chain.push(cur);
            cur = self.nodes[cur as usize].parent;
        }
        let mut p = self.root.clone();
        for &c in chain.iter().rev() {
            p.push(self.name(c));
        }
        p
    }

    /// Liegt `i` in `dir` (oder ist `dir` selbst)?
    pub fn is_within(&self, i: u32, dir: u32) -> bool {
        let mut cur = i;
        while cur != NONE {
            if cur == dir {
                return true;
            }
            cur = self.nodes[cur as usize].parent;
        }
        false
    }

    fn push_raw(&mut self, parent: u32, name: &str, key: &str, attrs: u32, size: u64, mtime: u32) -> u32 {
        let name_off = self.names.len() as u32;
        self.names.push_str(name);
        let key_off = self.keys.len() as u32;
        self.keys.extend_from_slice(key.as_bytes());
        self.keys.push(0);
        let idx = self.nodes.len() as u32;
        self.nodes.push(Node {
            parent,
            name_off,
            key_off,
            name_len: name.len().min(u16::MAX as usize) as u16,
            key_len: key.len().min(u16::MAX as usize) as u16,
            attrs: attrs & !DEAD,
            mtime,
            size: if attrs & DIRECTORY != 0 { 0 } else { size },
        });
        idx
    }

    /// Alle Einträge eines frisch gelesenen Ordners als Kinder von `dir` anhängen.
    /// Gibt die neuen Eintragsnummern zurück. Nur einmal je Ordner (beim Durchlaufen).
    pub(crate) fn append_listing(&mut self, dir: u32, l: &Listing) -> std::ops::Range<u32> {
        let start = self.nodes.len() as u32;
        for i in l.live_indices() {
            let e = l.entry(i);
            self.push_raw(dir, l.name(i), l.key(i), e.attrs, e.size, mtime_of(e.modified));
        }
        let end = self.nodes.len() as u32;
        if end > start {
            let d = &mut self.nodes[dir as usize];
            if d.is_dir() && d.size == 0 {
                d.size = (start as u64) | (((end - start) as u64) << 32);
            } else {
                self.extra.entry(dir).or_default().extend(start..end);
            }
        }
        start..end
    }

    /// Einen einzelnen neuen Eintrag unter `dir` anhängen (Live-Aktualisierung).
    pub(crate) fn add_child(&mut self, dir: u32, name: &str, attrs: u32, size: u64, mtime: u32) -> u32 {
        let mut key = String::with_capacity(name.len());
        fold_into(&mut key, name);
        let i = self.push_raw(dir, name, &key, attrs, size, mtime);
        self.extra.entry(dir).or_default().push(i);
        i
    }

    /// Einen getrennt aufgebauten Teilbaum `sub` (dessen Wurzel = Ordner `dir`) unter `dir` einhängen.
    pub(crate) fn graft(&mut self, dir: u32, sub: &Index) {
        if sub.nodes.len() <= 1 {
            return;
        }
        let base = self.nodes.len() as u32;
        let map = |k: u32| if k == 0 { dir } else { base + k - 1 };
        let pack = |size: u64| -> u64 {
            let (first, count) = (size as u32, (size >> 32) as u32);
            if count == 0 {
                0
            } else {
                map(first) as u64 | ((count as u64) << 32)
            }
        };
        for k in 1..sub.nodes.len() as u32 {
            let n = *sub.node(k);
            let new = self.push_raw(map(n.parent), sub.name(k), sub.key(k), n.attrs, n.size, n.mtime);
            let m = &mut self.nodes[new as usize];
            if n.is_dir() {
                m.size = pack(n.size);
            }
            if !n.is_alive() {
                m.attrs |= DEAD;
                self.dead += 1;
            }
        }
        let root_kids = pack(sub.nodes[0].size);
        if root_kids != 0 {
            let d = &mut self.nodes[dir as usize];
            if d.is_dir() && d.size == 0 {
                d.size = root_kids;
            } else {
                let (first, count) = (root_kids as u32, (root_kids >> 32) as u32);
                self.extra.entry(dir).or_default().extend(first..first + count);
            }
        }
        for (d, kids) in &sub.extra {
            self.extra.entry(map(*d)).or_default().extend(kids.iter().map(|&k| map(k)));
        }
    }

    /// Metadaten eines vorhandenen Eintrags auffrischen (Art bleibt gleich).
    pub(crate) fn set_meta(&mut self, i: u32, attrs: u32, size: u64, mtime: u32) {
        let n = &mut self.nodes[i as usize];
        let keep = n.attrs & (DIRECTORY | DEAD);
        n.attrs = (attrs & !(DIRECTORY | DEAD)) | keep;
        n.mtime = mtime;
        if !n.is_dir() {
            n.size = size;
        }
    }

    /// Alle Kinder (auch gelöschte) eines Ordners.
    pub(crate) fn children(&self, dir: u32) -> impl Iterator<Item = u32> + '_ {
        let n = &self.nodes[dir as usize];
        let (first, count) = if n.is_dir() { (n.size as u32, (n.size >> 32) as u32) } else { (0, 0) };
        let extra = self.extra.get(&dir).map(|v| v.as_slice()).unwrap_or(&[]);
        (first..first + count).chain(extra.iter().copied())
    }

    /// Vorhandenes Kind von `dir` mit diesem Namen (Groß/klein egal, wie NTFS).
    pub fn find_child(&self, dir: u32, name: &str) -> Option<u32> {
        let mut key = String::with_capacity(name.len());
        fold_into(&mut key, name);
        let lower = name.to_lowercase();
        self.children(dir).find(|&c| {
            self.is_alive(c) && self.key(c) == key && (self.name(c) == name || self.name(c).to_lowercase() == lower)
        })
    }

    /// Eintrag zu einem Pfad relativ zur Wurzel (`a\b\c.txt`; leer = Wurzel).
    pub fn lookup(&self, rel: &str) -> Option<u32> {
        let mut cur = 0u32;
        for part in rel.split(['\\', '/']).filter(|p| !p.is_empty()) {
            if !self.is_dir(cur) {
                return None;
            }
            cur = self.find_child(cur, part)?;
        }
        Some(cur)
    }

    /// Eintrag zu einem absoluten Pfad, wenn er unter der Wurzel liegt.
    pub fn lookup_path(&self, path: &Path) -> Option<u32> {
        let rel = relative_to(&self.root, path)?;
        self.lookup(&rel)
    }

    /// Eintrag samt allen Nachkommen als gelöscht markieren.
    pub(crate) fn kill(&mut self, i: u32) {
        if i == 0 {
            return;
        }
        let mut stack = vec![i];
        while let Some(c) = stack.pop() {
            if !self.nodes[c as usize].is_alive() {
                continue;
            }
            if self.nodes[c as usize].is_dir() {
                stack.extend(self.children(c));
            }
            self.nodes[c as usize].attrs |= DEAD;
            self.dead += 1;
        }
    }

    /// Soll in diesen Ordner abgestiegen werden? Verknüpfungen (Junctions, Symlinks) nie:
    /// sie führen zu Doppelten oder Schleifen.
    pub(crate) fn descend(&self, i: u32) -> bool {
        let a = self.nodes[i as usize].attrs;
        a & DIRECTORY != 0 && a & REPARSE == 0 && a & DEAD == 0
    }
}

/// `path` relativ zu `root` (Groß/klein egal), mit `\` getrennt. `None`, wenn außerhalb.
pub fn relative_to(root: &Path, path: &Path) -> Option<String> {
    let r = norm(root);
    let p = norm(path);
    let head = p.get(..r.len())?;
    if !head.eq_ignore_ascii_case(&r) && head.to_lowercase() != r.to_lowercase() {
        return None;
    }
    let rest = &p[r.len()..];
    if !rest.is_empty() && !r.ends_with('\\') && !rest.starts_with('\\') {
        return None; // "C:\Daten" ist nicht in "C:\Dat"
    }
    Some(rest.trim_start_matches('\\').to_string())
}

fn norm(p: &Path) -> String {
    let mut s = p.to_string_lossy().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        if !rest.starts_with("UNC\\") {
            s = rest.to_string();
        }
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(entries: &[(&str, bool, u64)]) -> Listing {
        let mut l = Listing::new();
        for &(n, dir, size) in entries {
            l.push(n, if dir { DIRECTORY } else { 0 }, size, 133_000_000_000_000_000);
        }
        l
    }

    fn sample() -> Index {
        let mut ix = Index::new(Path::new("C:\\"));
        let top = ix.append_listing(0, &listing(&[("Users", true, 0), ("pagefile.sys", false, 99)]));
        let users = top.start;
        let u = ix.append_listing(users, &listing(&[("Anna", true, 0), ("Public", true, 0)]));
        ix.append_listing(u.start, &listing(&[("Bär.txt", false, 5), ("Bar.txt", false, 6)]));
        ix
    }

    #[test]
    fn paths_and_lookup() {
        let ix = sample();
        let f = ix.lookup("Users\\anna\\bär.TXT").unwrap();
        assert_eq!(ix.name(f), "Bär.txt");
        assert_eq!(ix.path(f), PathBuf::from("C:\\Users\\Anna\\Bär.txt"));
        // Akzent-gefaltet gleich, aber NTFS unterscheidet: zwei Einträge.
        let g = ix.lookup("users/ANNA/bar.txt").unwrap();
        assert_ne!(f, g);
        assert_eq!(ix.size(g), 6);
        assert_eq!(ix.lookup(""), Some(0));
        assert!(ix.lookup("Users\\Nobody").is_none());
        assert_eq!(ix.lookup_path(Path::new("c:\\users\\public")).map(|i| ix.name(i)), Some("Public"));
        assert_eq!(ix.live_len(), 6);
        assert_eq!(ix.path(0), PathBuf::from("C:\\"));
    }

    #[test]
    fn kill_subtree_and_add() {
        let mut ix = sample();
        let users = ix.lookup("Users").unwrap();
        ix.kill(users);
        assert!(ix.lookup("Users\\Anna").is_none());
        assert_eq!(ix.live_len(), 1);
        let n = ix.add_child(0, "Neu", DIRECTORY, 0, 1);
        let f = ix.add_child(n, "a.txt", 0, 3, 1);
        assert_eq!(ix.lookup("neu\\A.TXT"), Some(f));
        assert_eq!(ix.size(f), 3);
        // Schlüssel wachsen weiter mit der Eintragsnummer.
        assert!(ix.nodes.windows(2).all(|w| w[0].key_off < w[1].key_off));
    }

    #[test]
    fn relative_paths() {
        let r = Path::new("C:\\Daten");
        assert_eq!(relative_to(r, Path::new("c:\\daten\\a\\b")).as_deref(), Some("a\\b"));
        assert_eq!(relative_to(r, Path::new("C:\\Daten")).as_deref(), Some(""));
        assert!(relative_to(r, Path::new("C:\\Datenbank")).is_none());
        assert_eq!(relative_to(Path::new("C:\\"), Path::new("C:\\x")).as_deref(), Some("x"));
        assert_eq!(relative_to(Path::new("C:\\"), Path::new("\\\\?\\C:\\x")).as_deref(), Some("x"));
    }
}
