//! Lunox Files im gemeinsamen Aussehen aller Lunox-Programme. Lesen und Schreiben macht der Baustein
//! `gemeinsam.rs` (unverändert aus Lunox Deck), hier steht nur, was dieses Programm davon nimmt.
//! Fehlt die gemeinsame Datei oder ist sie unlesbar, gilt das eigene Aussehen. Anlegen darf sie nur Lunox OS.

use crate::gemeinsam::{self, Fehler, Felder, Gemeinsam, Stempel};
use crate::grund;
use crate::jahreszeit::NAMEN;
use crate::relief::Werte;
use crate::theme;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Kennung in den gemeinsamen Dateien und in der exe (`build.rs`).
pub const KENNUNG: &str = "Lunox-Files";

/// Der Teil des gemeinsamen Looks, den dieses Programm kennt.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub hell: bool,
    /// Farbton in Grad, 0 ist Signalrot.
    pub farbton: f32,
    pub relief: Werte,
    /// Hintergrund und Glastafeln, hier nur gelesen.
    pub grund: grund::Werte,
    /// Gemeinsame Oberflächengröße in Prozent (75 bis 130), hier nur gelesen.
    pub groesse: f32,
    /// Schlicht oder Glas, und wie viel sich bewegt: nur für `wirksam`, hier nur gelesen.
    /// "glas", "schlicht" oder "polar".
    pub stil: &'static str,
    pub bewegung: f32,
    /// Tempo des Grundes und was in „Polarlicht“ fällt (`jahreszeit::NAMEN`).
    pub hg_tempo: f32,
    pub jahreszeit: &'static str,
    /// Fertiger Look (`theme::FERTIG`), "" keiner. Ist einer gewählt, ist `stil` "polar".
    pub fertig: &'static str,
}

pub const STILE: [&str; 3] = ["glas", "schlicht", "polar"];

impl Default for Look {
    fn default() -> Self {
        Look { hell: false, farbton: 0.0, relief: Werte::NORMAL, grund: grund::Werte::NORMAL, groesse: 100.0, stil: STILE[0], bewegung: 50.0, hg_tempo: 50.0, jahreszeit: NAMEN[0], fertig: "" }
    }
}

impl Look {
    fn felder(&self) -> Felder {
        let (r, g) = (&self.relief, &self.grund);
        let v = json!({ "hell": self.hell, "farbton": self.farbton, "relief": r.tiefe,
            "relief_glanz": r.glanz, "relief_licht": r.licht, "relief_ecken": r.ecken,
            "hintergrund": g.bild, "hg_staerke": g.staerke, "toenung": g.toenung, "unschaerfe": g.unschaerfe,
            "brechung": g.brechung, "schatten": g.schatten, "ecken": g.ecken,
            "groesse": self.groesse, "stil": self.stil, "bewegung": self.bewegung,
            "hg_tempo": self.hg_tempo, "jahreszeit": self.jahreszeit,
            "look": self.fertig });
        v.as_object().cloned().unwrap_or_default()
    }
    fn aus(f: &Felder) -> Look {
        let zahl = |n: &str, bis: f32| f.get(n).and_then(Value::as_f64).map_or(0.0, |x| (x as f32).clamp(0.0, bis));
        Look {
            hell: f.get("hell").and_then(Value::as_bool).unwrap_or(false),
            farbton: zahl("farbton", 360.0),
            relief: Werte {
                tiefe: zahl("relief", 100.0),
                glanz: zahl("relief_glanz", 100.0),
                licht: zahl("relief_licht", 100.0),
                ecken: zahl("relief_ecken", 100.0),
            },
            grund: grund::Werte {
                bild: grund::kennung(f.get("hintergrund").and_then(Value::as_str).unwrap_or_default()),
                staerke: zahl("hg_staerke", 100.0),
                toenung: zahl("toenung", 100.0),
                unschaerfe: zahl("unschaerfe", 100.0),
                brechung: zahl("brechung", 100.0),
                schatten: zahl("schatten", 100.0),
                ecken: zahl("ecken", 100.0),
            },
            groesse: f.get("groesse").and_then(Value::as_f64).map_or(100.0, |x| (x as f32).clamp(75.0, 130.0)),
            stil: wahl(f, "stil", &STILE),
            bewegung: zahl("bewegung", 100.0),
            hg_tempo: zahl("hg_tempo", 100.0),
            jahreszeit: wahl(f, "jahreszeit", &NAMEN),
            fertig: wahl(f, "look", &theme::FERTIG),
        }
    }
}

/// Der Eintrag, wenn er bekannt ist, sonst der erste.
pub fn wahl(f: &Felder, name: &str, bekannt: &[&'static str]) -> &'static str {
    let wert = f.get(name).and_then(Value::as_str);
    bekannt.iter().find(|b| Some(**b) == wert).copied().unwrap_or(bekannt[0])
}

/// `None`, wenn Lunox Files sein eigenes Aussehen nimmt. Ohne Eintrag folgt es.
fn look(g: &Gemeinsam) -> Option<Look> {
    (g.aussehen().is_some() && g.folgt(KENNUNG).unwrap_or(true)).then(|| {
        let mut f = g.look(KENNUNG, &Look::default().felder());
        // Wer hier selbst einen anderen Stil gewählt hat, bleibt dabei, bis er „Wie alle“ nimmt
        let eigen = g.ausnahmen(KENNUNG);
        if eigen.is_none_or(|a| !a.contains_key("look")) && eigen.and_then(|a| a.get("stil")).is_some_and(|s| s != "polar") {
            f.insert("look".into(), "".into());
        }
        if f.get("look").and_then(Value::as_str).is_some_and(|l| theme::fertig_nr(l) > 0) {
            f.insert("stil".into(), "polar".into());
        }
        gemeinsam::wirksam(&mut f);
        Look::aus(&f)
    })
}

/// Änderung am eigenen Eintrag. Der Look für alle wird von hier aus nie verändert.
#[derive(Clone, Debug)]
enum Aenderung {
    Feld(String, Value),
    WieAlle,
    Eigenes,
}

/// Ausnahmen, die die anderen Programme nicht kennen: Sie zählen bei „Wie alle“ nicht und bleiben dort stehen.
fn nur_hier(feld: &str, wert: &Value) -> bool {
    feld == "jahreszeit" || (feld == "stil" && wert.as_str() == Some("polar"))
}

fn anwenden(g: &mut Gemeinsam, a: &Aenderung) {
    match a {
        Aenderung::Feld(n, v) => g.abweichen(KENNUNG, n, v.clone()),
        Aenderung::WieAlle => {
            g.folgen(KENNUNG, true);
            // „Polarlicht“ und die Jahreszeit kennen die anderen noch nicht: Sie bleiben
            let bleibt: Vec<(String, Value)> = g.ausnahmen(KENNUNG).into_iter().flatten().filter(|(n, v)| nur_hier(n, v)).map(|(n, v)| (n.clone(), v.clone())).collect();
            g.ausnahmen_weg(KENNUNG);
            for (n, v) in bleibt {
                g.ausnahme(KENNUNG, &n, Some(v));
            }
        }
        Aenderung::Eigenes => g.folgen(KENNUNG, false),
    }
}

fn ordner() -> Option<PathBuf> {
    gemeinsam::ordner(None)
}

/// Schreiben kann warten müssen, wenn ein anderes Programm gerade dran ist: ein paar Versuche.
fn geduldig(mut f: impl FnMut() -> Result<(), Fehler>) {
    for _ in 0..4 {
        if f() != Err(Fehler::Belegt) {
            break;
        }
    }
}

// ---------- Beobachten (läuft im Laufwerks-Faden mit, einmal je Sekunde) ----------

static NEU: Mutex<Option<Option<Gemeinsam>>> = Mutex::new(None);
/// Laufende Schreibvorgänge. Solange einer läuft, ist `NEU` womöglich älter als das, was das Fenster zeigt.
static SCHREIBT: AtomicUsize = AtomicUsize::new(0);
static WUNSCH: Mutex<Option<Felder>> = Mutex::new(None);

/// Zuletzt gesehene Stände der beiden Dateien.
#[derive(Default)]
pub struct Gesehen {
    datei: Stempel,
    wunsch: Stempel,
}

/// Nachsehen, ob sich etwas geändert hat. `true`: das Fenster soll neu zeichnen.
pub fn nachsehen(g: &mut Gesehen, wuensche: bool) -> bool {
    let Some(d) = ordner() else { return false };
    let mut neu = false;
    let st = gemeinsam::stempel(&d);
    if st != g.datei {
        match gemeinsam::lesen(&d) {
            // Gerade festgehalten: in einer Sekunde noch einmal
            Err(Fehler::Belegt) => {}
            r => {
                g.datei = st;
                *NEU.lock().unwrap() = Some(r.ok());
                neu = true;
            }
        }
    }
    let st = gemeinsam::wunsch_stempel(&d, KENNUNG);
    if wuensche && st != g.wunsch {
        match gemeinsam::wunsch(&d, KENNUNG) {
            Err(Fehler::Belegt) => {}
            r => {
                g.wunsch = st;
                if let Some(w) = r.ok().filter(|w| !w.is_empty()) {
                    *WUNSCH.lock().unwrap() = Some(w);
                    neu = true;
                }
            }
        }
    }
    neu
}

/// Offene Wünsche von Lunox OS. Nach dem Übernehmen und Sichern `wuensche_erledigt` aufrufen.
pub fn wuensche() -> Option<Felder> {
    WUNSCH.lock().unwrap().take()
}
pub fn wuensche_erledigt(w: Felder) {
    if let Some(d) = ordner() {
        std::thread::spawn(move || geduldig(|| gemeinsam::wunsch_erledigt(&d, KENNUNG, &w)));
    }
}

/// Was das Fenster über die gemeinsame Datei weiß.
#[derive(Default)]
pub struct Stand {
    datei: Option<Gemeinsam>,
    offen: Vec<Aenderung>,
    seit: Option<Instant>,
}

impl Stand {
    pub fn laden() -> Stand {
        Stand { datei: ordner().and_then(|d| gemeinsam::lesen(&d).ok()), ..Default::default() }
    }

    pub fn eingerichtet(&self) -> bool {
        self.datei.as_ref().is_some_and(|g| g.einrichtung().fertig)
    }

    pub fn look(&self) -> Option<Look> {
        self.datei.as_ref().and_then(look)
    }

    /// Gibt es einen gemeinsamen Look, und gilt er hier ohne Ausnahme?
    pub fn wie_alle(&self) -> Option<bool> {
        let g = self.datei.as_ref().filter(|g| g.aussehen().is_some())?;
        Some(g.folgt(KENNUNG).unwrap_or(true) && g.ausnahmen(KENNUNG).is_none_or(|a| a.iter().all(|(n, v)| nur_hier(n, v))))
    }

    /// Umgestellt, während das Programm folgt: wird eine Ausnahme nur für dieses Programm.
    pub fn umstellen(&mut self, neu: Look) {
        let Some(alt) = self.look() else { return };
        let alt = alt.felder();
        for (n, v) in neu.felder() {
            if alt.get(&n).is_some_and(|a| gemeinsam::gleich(a, &v)) {
                continue;
            }
            self.offen.retain(|a| !matches!(a, Aenderung::Feld(m, _) if *m == n));
            self.merken(Aenderung::Feld(n, v));
        }
    }

    pub fn wie_alle_setzen(&mut self, an: bool) {
        self.offen.clear();
        self.merken(if an { Aenderung::WieAlle } else { Aenderung::Eigenes });
    }

    fn merken(&mut self, a: Aenderung) {
        if let Some(g) = &mut self.datei {
            anwenden(g, &a);
        }
        self.offen.push(a);
        self.seit = Some(Instant::now());
    }

    /// Einmal pro Bild. `true`, wenn von außen ein neuer Stand kam. Geschrieben wird erst nach 0,5 s Ruhe
    /// und nie im Fensterfaden, denn das kann auf ein anderes Programm warten.
    pub fn bild(&mut self, ctx: &egui::Context) -> bool {
        if let Some(s) = self.seit {
            let ruhe = Duration::from_millis(500);
            if s.elapsed() < ruhe {
                ctx.request_repaint_after(ruhe - s.elapsed());
                return false;
            }
            if let Some(f) = self.auftrag() {
                SCHREIBT.fetch_add(1, Ordering::SeqCst);
                *NEU.lock().unwrap() = None;
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    f();
                    // Frisch nachlesen: So kommt auch an, was andere inzwischen geändert haben
                    if let Some(g) = ordner().and_then(|d| gemeinsam::lesen(&d).ok()) {
                        *NEU.lock().unwrap() = Some(Some(g));
                    }
                    SCHREIBT.fetch_sub(1, Ordering::SeqCst);
                    ctx.request_repaint();
                });
            }
        }
        if SCHREIBT.load(Ordering::SeqCst) > 0 {
            return false;
        }
        match NEU.lock().unwrap().take() {
            Some(d) if d != self.datei => {
                self.datei = d;
                true
            }
            _ => false,
        }
    }

    fn auftrag(&mut self) -> Option<impl FnOnce() + Send + 'static> {
        self.seit = None;
        let offen = std::mem::take(&mut self.offen);
        let d = ordner().filter(|_| !offen.is_empty())?;
        Some(move || geduldig(|| gemeinsam::aendern(&d, None, |g| offen.iter().for_each(|a| anwenden(g, a))).map(|_| ())))
    }

    /// Offene Änderungen sofort schreiben, vor dem Beenden oder Wechseln.
    pub fn sichern(&mut self) {
        if let Some(f) = self.auftrag() {
            f();
        }
    }
}

/// Steckbrief: was von außen einstellbar ist. Geschrieben beim Start und nach jeder Änderung.
pub fn steckbrief(schalter: &[(&str, &str, bool)]) {
    let Some(d) = ordner() else { return };
    let exe = std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let schalter: Vec<Value> = schalter
        .iter()
        .map(|(id, name, wert)| json!({ "id": id, "name": name, "gruppe": "Ansicht", "art": "an_aus", "wert": wert }))
        .collect();
    let v = json!({
        "fassung": 1, "name": flink_core::name::APP, "kurz": "Schneller Datei-Explorer",
        "exe": exe, "bau": crate::fassung::eigene(), "schalter": schalter,
    });
    let brief = v.as_object().cloned().unwrap_or_default();
    std::thread::spawn(move || geduldig(|| gemeinsam::steckbrief_schreiben(&d, KENNUNG, &brief)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waehrend_des_schreibens_gilt_kein_alter_stand() {
        let (mut s, ctx) = (Stand::default(), egui::Context::default());
        *NEU.lock().unwrap() = Some(Some(Gemeinsam::default()));
        SCHREIBT.store(1, Ordering::SeqCst);
        assert!(!s.bild(&ctx) && s.datei.is_none());
        SCHREIBT.store(0, Ordering::SeqCst);
        assert!(s.bild(&ctx) && s.datei.is_some());
    }

    #[test]
    fn gemeinsamer_look_gilt_ausser_bei_eigenem_stil() {
        let o = std::env::temp_dir().join(format!("lunox-files-look-fertig-{}", std::process::id()));
        std::fs::create_dir_all(&o).unwrap();
        let g = |eigen: Value| {
            std::fs::write(o.join("gemeinsam.json"), json!({ "fassung": 1, "aussehen": { "stil": "glas", "look": "kupfer" }, "apps": { KENNUNG: { "ausnahmen": eigen } } }).to_string()).unwrap();
            gemeinsam::lesen(&o).unwrap()
        };
        let l = look(&g(json!({}))).unwrap();
        assert_eq!((l.fertig, l.stil), ("kupfer", "polar"));
        assert_eq!(look(&g(json!({ "stil": "schlicht" }))).unwrap().fertig, "");
        assert_eq!(look(&g(json!({ "stil": "glas", "look": "nacht" }))).unwrap().fertig, "nacht");
        assert_eq!(look(&g(json!({ "look": "" }))).unwrap().fertig, "");
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn folgt_ohne_eintrag_und_ausnahme_geht_vor() {
        let o = std::env::temp_dir().join(format!("lunox-files-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        let alle = json!({ "hell": true, "farbton": 120, "relief": 80, "fremd": 7, "hintergrund": "eigen-3", "toenung": 0 });
        std::fs::write(o.join("gemeinsam.json"), json!({ "fassung": 1, "aussehen": alle, "apps": {} }).to_string()).unwrap();
        let g = gemeinsam::lesen(&o).unwrap();
        let l = look(&g).unwrap();
        assert!(l.hell && l.farbton == 120.0 && l.relief.tiefe == 80.0 && l.relief.licht == 25.0);
        assert!(l.grund.bild == "rauchrot" && l.grund.toenung == 0.0 && l.grund.staerke == 100.0);
        assert_eq!((l.stil, l.jahreszeit, l.hg_tempo), ("glas", "auto", 50.0));
        // „Polarlicht“ gilt nur hier und bleibt beim Schreiben erhalten
        let mut p = Stand { datei: Some(g.clone()), ..Default::default() };
        p.umstellen(Look { stil: "polar", ..l });
        assert!(p.look().unwrap().stil == "polar" && p.offen.len() == 1);
        assert_eq!(p.wie_alle(), Some(true));
        let pl = p.look().unwrap();
        p.umstellen(Look { jahreszeit: "winter", ..pl });
        assert_eq!(p.wie_alle(), Some(true));
        p.wie_alle_setzen(true);
        let pl = p.look().unwrap();
        assert_eq!((pl.stil, pl.jahreszeit), ("polar", "winter"));
        let mut s = Stand { datei: Some(g), ..Default::default() };
        assert_eq!(s.wie_alle(), Some(true));
        s.umstellen(Look { hell: false, ..l });
        assert!(!s.look().unwrap().hell && s.wie_alle() == Some(false) && s.offen.len() == 1);
        // zurück auf den gemeinsamen Wert: keine Ausnahme mehr
        s.umstellen(l);
        assert_eq!((s.wie_alle(), s.offen.len()), (Some(true), 1));
        s.wie_alle_setzen(false);
        assert!(s.look().is_none());
        assert_eq!(s.datei.as_ref().unwrap().aussehen().unwrap(), alle.as_object().unwrap());
        let _ = std::fs::remove_dir_all(&o);
    }
}
