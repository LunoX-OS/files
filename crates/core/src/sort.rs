//! Sortieren: natürlich ("Datei 2" vor "Datei 10"), Groß/klein egal, Umlaute beim Grundbuchstaben,
//! Ordner zuerst. Arbeitet auf Index-Listen, die Einträge selbst bleiben liegen.

use crate::model::Listing;
use std::cmp::Ordering;

/// Wonach sortiert wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    /// Nach Endung (Ordner untereinander nach Name).
    Type,
    Size,
    Modified,
}

/// Sortiereinstellung einer Ansicht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortSpec {
    pub key: SortKey,
    pub descending: bool,
    /// Ordner immer vor Dateien (auch bei absteigender Sortierung).
    pub folders_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        SortSpec { key: SortKey::Name, descending: false, folders_first: true }
    }
}

impl SortSpec {
    pub fn new(key: SortKey, descending: bool) -> Self {
        SortSpec { key, descending, folders_first: true }
    }
}

/// Name "falten": klein, Akzente auf Grundbuchstaben, ß → ss. Ergebnis wird angehängt.
pub fn fold_into(out: &mut String, s: &str) {
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        match c {
            'ß' | 'ẞ' => out.push_str("ss"),
            'æ' | 'Æ' => out.push_str("ae"),
            'œ' | 'Œ' => out.push_str("oe"),
            _ => {
                for l in c.to_lowercase() {
                    out.push(base_letter(l));
                }
            }
        }
    }
}

/// Gefaltete Kopie (für Tests und Filterbegriffe).
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    fold_into(&mut out, s);
    out
}

fn base_letter(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ł' | 'ľ' | 'ĺ' | 'ļ' => 'l',
        'ñ' | 'ń' | 'ň' | 'ņ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ř' | 'ŗ' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => c,
    }
}

/// Natürlicher Vergleich zweier bereits gefalteter Schlüssel (Bytes in UTF-8).
/// Zahlenfolgen werden als Zahl verglichen, führende Nullen zählen nicht.
pub fn natural_cmp_keys(a: &[u8], b: &[u8]) -> Ordering {
    let (mut i, mut j) = (0usize, 0usize);
    loop {
        match (a.get(i), b.get(j)) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&x), Some(&y)) => {
                if x.is_ascii_digit() && y.is_ascii_digit() {
                    let si = i;
                    while i < a.len() && a[i].is_ascii_digit() {
                        i += 1;
                    }
                    let sj = j;
                    while j < b.len() && b[j].is_ascii_digit() {
                        j += 1;
                    }
                    let ra = strip_zeros(&a[si..i]);
                    let rb = strip_zeros(&b[sj..j]);
                    let o = ra.len().cmp(&rb.len()).then_with(|| ra.cmp(rb));
                    if o != Ordering::Equal {
                        return o;
                    }
                } else {
                    if x != y {
                        return x.cmp(&y);
                    }
                    i += 1;
                    j += 1;
                }
            }
        }
    }
}

fn strip_zeros(d: &[u8]) -> &[u8] {
    let mut k = 0;
    while k + 1 < d.len() && d[k] == b'0' {
        k += 1;
    }
    &d[k..]
}

/// Natürlicher Vergleich zweier beliebiger Namen (faltet selbst; für Einzelfälle gedacht).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    natural_cmp_keys(fold(a).as_bytes(), fold(b).as_bytes()).then_with(|| a.cmp(b))
}

fn ext_cmp(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

/// Vergleicht zwei Einträge nach `spec`. Ergibt eine strenge Gesamtordnung
/// (Namen sind im Ordner eindeutig), daher ist instabiles Sortieren deterministisch.
#[inline]
pub fn compare(l: &Listing, spec: &SortSpec, a: u32, b: u32) -> Ordering {
    let (ea, eb) = (l.entry(a), l.entry(b));
    let (da, db) = (ea.is_dir(), eb.is_dir());
    if spec.folders_first && da != db {
        return if da { Ordering::Less } else { Ordering::Greater };
    }
    let primary = match spec.key {
        SortKey::Name => Ordering::Equal,
        SortKey::Type => match (da, db) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => ext_cmp(l.ext(a), l.ext(b)),
        },
        SortKey::Size => {
            if da && db {
                l.dir_size(a).cmp(&l.dir_size(b))
            } else {
                ea.size.cmp(&eb.size)
            }
        }
        SortKey::Modified => ea.modified.cmp(&eb.modified),
    };
    let ord = primary.then_with(|| {
        natural_cmp_keys(l.key(a).as_bytes(), l.key(b).as_bytes())
            .then_with(|| l.name(a).cmp(l.name(b)))
            .then_with(|| a.cmp(&b))
    });
    if spec.descending {
        ord.reverse()
    } else {
        ord
    }
}

/// Index-Liste sortieren.
pub fn sort_indices(l: &Listing, view: &mut [u32], spec: &SortSpec) {
    view.sort_unstable_by(|&a, &b| compare(l, spec, a, b));
}

/// Zwei sortierte Index-Listen zusammenführen.
pub fn merge_sorted(l: &Listing, spec: &SortSpec, a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if compare(l, spec, b[j], a[i]) == Ordering::Less {
            out.push(b[j]);
            j += 1;
        } else {
            out.push(a[i]);
            i += 1;
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

/// Einen Index an der richtigen Stelle einer sortierten Liste einfügen.
pub fn insert_sorted(l: &Listing, spec: &SortSpec, view: &mut Vec<u32>, idx: u32) {
    let pos = view.partition_point(|&x| compare(l, spec, x, idx) == Ordering::Less);
    view.insert(pos, idx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::attr;

    fn names_sorted(input: &[&str], spec: SortSpec) -> Vec<String> {
        let mut l = Listing::new();
        for n in input {
            let a = if n.ends_with('/') { attr::DIRECTORY } else { 0 };
            l.push(n.trim_end_matches('/'), a, 0, 0);
        }
        let mut v: Vec<u32> = l.live_indices().collect();
        sort_indices(&l, &mut v, &spec);
        v.iter().map(|&i| l.name(i).to_string()).collect()
    }

    #[test]
    fn folders_by_reported_size() {
        let mut l = Listing::new();
        let a = l.push("klein", attr::DIRECTORY, 0, 0);
        let b = l.push("gross", attr::DIRECTORY, 0, 0);
        let c = l.push("mittel", attr::DIRECTORY, 0, 0);
        l.set_dir_size(a, 10);
        l.set_dir_size(b, 5000);
        l.set_dir_size(c, 300);
        let mut v: Vec<u32> = l.live_indices().collect();
        sort_indices(&l, &mut v, &SortSpec::new(SortKey::Size, true));
        let got: Vec<&str> = v.iter().map(|&i| l.name(i)).collect();
        assert_eq!(got, ["gross", "mittel", "klein"]);
    }

    #[test]
    fn natural_numbers() {
        let got = names_sorted(&["Datei 10", "Datei 2", "Datei 1", "Datei 20", "Datei 3"], SortSpec::default());
        assert_eq!(got, ["Datei 1", "Datei 2", "Datei 3", "Datei 10", "Datei 20"]);
    }

    #[test]
    fn natural_multiple_number_runs() {
        let got = names_sorted(&["v1.10.2", "v1.9.10", "v1.9.2", "v1.10.10"], SortSpec::default());
        assert_eq!(got, ["v1.9.2", "v1.9.10", "v1.10.2", "v1.10.10"]);
    }

    #[test]
    fn leading_zeros_are_deterministic() {
        let a = names_sorted(&["a1", "a01", "a001", "a2"], SortSpec::default());
        let b = names_sorted(&["a2", "a001", "a1", "a01"], SortSpec::default());
        assert_eq!(a, b);
        assert_eq!(a.last().unwrap(), "a2");
        assert!(natural_cmp("x007", "x7").is_ne());
        assert_eq!(natural_cmp("x007", "x8"), Ordering::Less);
    }

    #[test]
    fn huge_numbers_do_not_overflow() {
        assert_eq!(natural_cmp("n99999999999999999999999", "n100000000000000000000000"), Ordering::Less);
    }

    #[test]
    fn case_insensitive() {
        let got = names_sorted(&["beta", "Alpha", "alpha2", "Gamma", "BETA2"], SortSpec::default());
        assert_eq!(got, ["Alpha", "alpha2", "beta", "BETA2", "Gamma"]);
    }

    #[test]
    fn umlauts_sort_with_base_letter() {
        let got = names_sorted(&["Zebra", "Öl", "Apfel", "Äpfel2", "Ober", "Birne"], SortSpec::default());
        assert_eq!(got, ["Apfel", "Äpfel2", "Birne", "Ober", "Öl", "Zebra"]);
        assert_eq!(fold("Straße"), "strasse");
    }

    #[test]
    fn folders_first_also_descending() {
        let input = ["b.txt", "Zordner/", "a.txt", "Aordner/"];
        let asc = names_sorted(&input, SortSpec::default());
        assert_eq!(asc, ["Aordner", "Zordner", "a.txt", "b.txt"]);
        let desc = names_sorted(&input, SortSpec::new(SortKey::Name, true));
        assert_eq!(desc, ["Zordner", "Aordner", "b.txt", "a.txt"]);
        let mixed = names_sorted(&input, SortSpec { folders_first: false, ..Default::default() });
        assert_eq!(mixed, ["a.txt", "Aordner", "b.txt", "Zordner"]);
    }

    fn build(items: &[(&str, u32, u64, u64)]) -> Listing {
        let mut l = Listing::new();
        for (n, a, s, m) in items {
            l.push(n, *a, *s, *m);
        }
        l
    }

    fn sorted(l: &Listing, spec: SortSpec) -> Vec<&str> {
        let mut v: Vec<u32> = l.live_indices().collect();
        sort_indices(l, &mut v, &spec);
        v.iter().map(|&i| l.name(i)).collect()
    }

    #[test]
    fn by_type_size_date() {
        let l = build(&[
            ("b.txt", 0, 300, 3),
            ("a.pdf", 0, 100, 2),
            ("c.TXT", 0, 100, 1),
            ("ordner", attr::DIRECTORY, 0, 9),
            ("d", 0, 50, 2),
        ]);
        assert_eq!(sorted(&l, SortSpec::new(SortKey::Type, false)), ["ordner", "d", "a.pdf", "b.txt", "c.TXT"]);
        assert_eq!(sorted(&l, SortSpec::new(SortKey::Size, false)), ["ordner", "d", "a.pdf", "c.TXT", "b.txt"]);
        assert_eq!(sorted(&l, SortSpec::new(SortKey::Size, true)), ["ordner", "b.txt", "c.TXT", "a.pdf", "d"]);
        assert_eq!(sorted(&l, SortSpec::new(SortKey::Modified, false)), ["ordner", "c.TXT", "a.pdf", "d", "b.txt"]);
    }

    #[test]
    fn ties_broken_by_name_stably() {
        // Gleiche Größe: Reihenfolge nach Name, unabhängig von der Eingabereihenfolge.
        let a = build(&[("z", 0, 1, 0), ("m", 0, 1, 0), ("a", 0, 1, 0)]);
        let b = build(&[("a", 0, 1, 0), ("z", 0, 1, 0), ("m", 0, 1, 0)]);
        let spec = SortSpec::new(SortKey::Size, false);
        assert_eq!(sorted(&a, spec), ["a", "m", "z"]);
        assert_eq!(sorted(&b, spec), ["a", "m", "z"]);
    }

    #[test]
    fn merge_and_insert_keep_order() {
        let mut l = Listing::new();
        for n in ["Datei 5", "Datei 1", "Datei 30"] {
            l.push(n, 0, 0, 0);
        }
        let spec = SortSpec::default();
        let mut a: Vec<u32> = (0..3).collect();
        sort_indices(&l, &mut a, &spec);
        let r = l.append(&{
            let mut c = Listing::new();
            c.push("Datei 2", 0, 0, 0);
            c.push("Datei 40", 0, 0, 0);
            c
        });
        let mut b: Vec<u32> = r.collect();
        sort_indices(&l, &mut b, &spec);
        let mut m = merge_sorted(&l, &spec, &a, &b);
        let x = l.push("Datei 10", 0, 0, 0);
        insert_sorted(&l, &spec, &mut m, x);
        let got: Vec<&str> = m.iter().map(|&i| l.name(i)).collect();
        assert_eq!(got, ["Datei 1", "Datei 2", "Datei 5", "Datei 10", "Datei 30", "Datei 40"]);
    }
}
