//! Filter-als-du-tippst: mehrere Wörter = alle müssen vorkommen, `*` und `?` als Platzhalter.
//! Groß/klein und Akzente egal (verglichen wird mit dem gefalteten Schlüssel).

use crate::model::Listing;
use crate::sort::fold;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Term {
    Sub(String),
    Glob(Vec<u8>),
}

/// Ein Filterausdruck.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    folded: String,
    terms: Vec<Term>,
}

impl Filter {
    pub fn new(query: &str) -> Self {
        let folded = fold(query);
        let terms = folded
            .split_whitespace()
            .map(|t| {
                if t.contains(['*', '?']) {
                    Term::Glob(t.as_bytes().to_vec())
                } else {
                    Term::Sub(t.to_string())
                }
            })
            .collect();
        Filter { folded, terms }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    fn has_glob(&self) -> bool {
        self.terms.iter().any(|t| matches!(t, Term::Glob(_)))
    }

    /// Prüft einen gefalteten Schlüssel (siehe [`Listing::key`]).
    pub fn matches_key(&self, key: &str) -> bool {
        self.terms.iter().all(|t| match t {
            Term::Sub(s) => key.contains(s.as_str()),
            Term::Glob(p) => glob_match(p, key.as_bytes()),
        })
    }

    /// Prüft einen beliebigen Namen (faltet selbst).
    pub fn matches_name(&self, name: &str) -> bool {
        self.is_empty() || self.matches_key(&fold(name))
    }

    /// Wenn `true`, ist jeder Treffer dieses Filters auch ein Treffer von `prev`; dann reicht es,
    /// die bisherige Trefferliste weiter einzuschränken (schnell beim Weitertippen).
    pub fn refines(&self, prev: &Filter) -> bool {
        !prev.is_empty()
            && !prev.has_glob()
            && !self.has_glob()
            && self.folded.trim_start().starts_with(prev.folded.trim_start())
    }

    /// Treffer aus `src` (Reihenfolge bleibt erhalten).
    pub fn apply(&self, l: &Listing, src: &[u32]) -> Vec<u32> {
        if self.is_empty() {
            return src.to_vec();
        }
        src.iter().copied().filter(|&i| self.matches_key(l.key(i))).collect()
    }
}

/// `*` = beliebig viele Zeichen, `?` = genau ein Byte. Muss den ganzen Namen treffen.
fn glob_match(p: &[u8], s: &[u8]) -> bool {
    let (mut pi, mut si) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(sp) = star {
            pi = sp + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(names: &[&str]) -> Listing {
        let mut l = Listing::new();
        for n in names {
            l.push(n, 0, 0, 0);
        }
        l
    }

    fn hits(f: &str, names: &[&str]) -> Vec<String> {
        let l = listing(names);
        let all: Vec<u32> = l.live_indices().collect();
        Filter::new(f).apply(&l, &all).iter().map(|&i| l.name(i).to_string()).collect()
    }

    const NAMES: &[&str] = &["Urlaub 2024.jpg", "urlaub-plan.docx", "Rechnung März.pdf", "notizen.txt", "Bild.JPG"];

    #[test]
    fn empty_filter_keeps_all() {
        assert_eq!(hits("", NAMES).len(), NAMES.len());
        assert_eq!(hits("   ", NAMES).len(), NAMES.len());
    }

    #[test]
    fn substring_case_insensitive() {
        assert_eq!(hits("URLAUB", NAMES), ["Urlaub 2024.jpg", "urlaub-plan.docx"]);
        assert_eq!(hits("jpg", NAMES), ["Urlaub 2024.jpg", "Bild.JPG"]);
    }

    #[test]
    fn all_words_must_match() {
        assert_eq!(hits("urlaub jpg", NAMES), ["Urlaub 2024.jpg"]);
        assert!(hits("urlaub xyz", NAMES).is_empty());
    }

    #[test]
    fn umlauts_and_accents() {
        assert_eq!(hits("marz", NAMES), ["Rechnung März.pdf"]);
        assert_eq!(hits("MÄRZ", NAMES), ["Rechnung März.pdf"]);
    }

    #[test]
    fn wildcards() {
        assert_eq!(hits("*.jpg", NAMES), ["Urlaub 2024.jpg", "Bild.JPG"]);
        assert_eq!(hits("bild.?pg", NAMES), ["Bild.JPG"]);
        assert_eq!(hits("u*plan*", NAMES), ["urlaub-plan.docx"]);
        assert!(hits("*.png", NAMES).is_empty());
    }

    #[test]
    fn refine_rules() {
        let a = Filter::new("url");
        let b = Filter::new("urla");
        let c = Filter::new("urla jp");
        assert!(b.refines(&a));
        assert!(c.refines(&b));
        assert!(!a.refines(&b));
        assert!(!Filter::new("*.jpg").refines(&Filter::new("*")));
        assert!(!a.refines(&Filter::new("")));
        // Eingrenzen liefert dasselbe wie neu filtern.
        let l = listing(NAMES);
        let all: Vec<u32> = l.live_indices().collect();
        let step = c.apply(&l, &a.apply(&l, &all));
        assert_eq!(step, c.apply(&l, &all));
    }
}
