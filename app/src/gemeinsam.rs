//! Was alle Lunox-Programme teilen: `gemeinsam.json` (Look fuer alle, Ausnahmen je Programm), Steckbriefe und Wuensche.
//! Der Baustein steht fuer sich (nur serde_json und windows) und ist in jedem Lunox-Programm derselbe. Geaendert wird er
//! in lunox-deck, festgelegt ist alles in lunox-os unter docs/Gemeinsame-Einstellungen.md.
//! Unbekannte Felder bleiben stehen, und eine Datei, die sich nicht lesen laesst, wird nie ueberschrieben.
#![allow(dead_code)] // Lunox OS braucht andere Teile davon als die Programme

use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexExW, ReleaseMutex, WaitForSingleObject, MUTEX_MODIFY_STATE, SYNCHRONIZATION_SYNCHRONIZE};

const DATEI: &str = "gemeinsam.json";
const SICHERUNG: &str = "gemeinsam.sicherung.json";
const FASSUNG: u32 = 1;
/// So lange wird auf ein anderes Programm gewartet, das gerade schreibt. Nicht aus der Fensterschleife aufrufen.
const GEDULD: Duration = Duration::from_millis(1500);

pub type Felder = Map<String, Value>;
/// Wann und wie gross: Ist das anders als zuletzt, hat jemand geschrieben. None: Es gibt die Datei nicht.
pub type Stempel = Option<(SystemTime, u64)>;

#[derive(Clone, PartialEq, Debug)]
pub enum Fehler {
    /// Es gibt die Datei noch nicht
    Fehlt,
    /// Sie ist da, aber kaputt. Dann bleibt sie, wie sie ist.
    Unlesbar(String),
    /// Ein anderes Programm haelt sie gerade fest: gleich noch einmal versuchen
    Belegt,
    Schreiben(String),
}

/// Der gemeinsame Ordner. `eigener`: was hinter `--ordner` steht, dann liegt er dort und nicht in den echten Dateien.
pub fn ordner(eigener: Option<&Path>) -> Option<PathBuf> {
    match eigener {
        Some(o) => Some(o.join("Lunox")),
        None => std::env::var_os("APPDATA").filter(|a| !a.is_empty()).map(|a| Path::new(&a).join("Lunox")),
    }
}

/// 100 und 100.0 sind dasselbe, und genauer als ein Regler muss es nicht sein
pub fn gleich(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => a as f32 == b as f32,
        _ => a == b,
    }
}

// ---------- gemeinsam.json ----------
/// Der ganze Inhalt, auch das, was dieses Programm nicht kennt
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Gemeinsam(Felder);

impl Gemeinsam {
    pub fn neu(aussehen: &Felder) -> Self {
        let mut f = Felder::new();
        f.insert("fassung".into(), FASSUNG.into());
        f.insert("aussehen".into(), Value::Object(aussehen.clone()));
        f.insert("apps".into(), json!({}));
        Self(f)
    }
    /// Der Look fuer alle, so wie er dasteht
    pub fn aussehen(&self) -> Option<&Felder> {
        self.0.get("aussehen")?.as_object()
    }
    fn app(&self, kennung: &str) -> Option<&Felder> {
        self.0.get("apps")?.get(kennung)?.as_object()
    }
    /// None: Fuer dieses Programm steht nichts da, dann gilt seine eigene Vorgabe
    pub fn folgt(&self, kennung: &str) -> Option<bool> {
        self.app(kennung)?.get("folgt")?.as_bool()
    }
    pub fn ausnahmen(&self, kennung: &str) -> Option<&Felder> {
        self.app(kennung)?.get("ausnahmen")?.as_object()
    }
    /// Der Look fuer ein Programm, das folgt: Ausnahme, dann gemeinsam, dann `vorgabe`. Ein Wert von falscher Art zaehlt nicht.
    /// Heraus kommen genau die Felder aus `vorgabe`, also die, die das Programm kennt.
    pub fn look(&self, kennung: &str, vorgabe: &Felder) -> Felder {
        self.aus(&[self.ausnahmen(kennung), self.aussehen()], vorgabe)
    }
    /// Dasselbe ohne Ausnahmen: der Look fuer alle
    pub fn look_fuer_alle(&self, vorgabe: &Felder) -> Felder {
        self.aus(&[self.aussehen()], vorgabe)
    }
    fn aus(&self, woher: &[Option<&Felder>], vorgabe: &Felder) -> Felder {
        let passt = |v: &&Value, vor: &Value| std::mem::discriminant(*v) == std::mem::discriminant(vor) && v.as_f64().is_none_or(|z| (z as f32).is_finite());
        vorgabe.iter().map(|(k, vor)| (k.clone(), woher.iter().flatten().filter_map(|f| f.get(k)).find(|v| passt(v, vor)).unwrap_or(vor).clone())).collect()
    }

    /// Ein Feld im Look fuer alle
    pub fn feld(&mut self, name: &str, wert: Value) {
        objekt(&mut self.0, "aussehen").insert(name.into(), wert);
    }
    pub fn folgen(&mut self, kennung: &str, folgt: bool) {
        self.app_mut(kennung).insert("folgt".into(), folgt.into());
    }
    /// Ein Feld, das nur in diesem Programm anders ist; None nimmt die Ausnahme weg
    pub fn ausnahme(&mut self, kennung: &str, feld: &str, wert: Option<Value>) {
        match wert {
            Some(w) => {
                objekt(self.app_mut(kennung), "ausnahmen").insert(feld.into(), w);
            }
            None if self.ausnahmen(kennung).is_some_and(|a| a.contains_key(feld)) => {
                objekt(self.app_mut(kennung), "ausnahmen").remove(feld);
            }
            None => {}
        }
    }
    /// So soll das Feld in diesem Programm sein: eine Ausnahme nur, wenn es vom gemeinsamen Wert abweicht
    pub fn abweichen(&mut self, kennung: &str, feld: &str, wert: Value) {
        let wie_alle = self.aussehen().and_then(|a| a.get(feld)).is_some_and(|v| gleich(v, &wert));
        self.ausnahme(kennung, feld, (!wie_alle).then_some(wert));
    }
    /// „Wie alle“
    pub fn ausnahmen_weg(&mut self, kennung: &str) {
        if self.ausnahmen(kennung).is_some_and(|a| !a.is_empty()) {
            self.app_mut(kennung).insert("ausnahmen".into(), json!({}));
        }
    }
    fn app_mut(&mut self, kennung: &str) -> &mut Felder {
        objekt(objekt(&mut self.0, "apps"), kennung)
    }

    pub fn einrichtung(&self) -> Einrichtung {
        let f = |k: &str| self.0.get("einrichtung")?.get(k);
        Einrichtung {
            fertig: f("fertig").and_then(Value::as_bool).unwrap_or(false),
            bildschirm: f("bildschirm").and_then(Value::as_str).unwrap_or_default().into(),
            server: f("server").and_then(Value::as_bool),
        }
    }
    pub fn einrichten(&mut self, e: &Einrichtung) {
        let f = objekt(&mut self.0, "einrichtung");
        f.insert("fertig".into(), e.fertig.into());
        f.insert("bildschirm".into(), e.bildschirm.clone().into());
        match e.server {
            Some(s) => _ = f.insert("server".into(), s.into()),
            None => _ = f.remove("server"),
        }
    }
}
/// Was Lunox OS nach dem Herunterladen einmal fragt. Bei `fertig` fragt kein Programm dasselbe noch einmal.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Einrichtung {
    pub fertig: bool,
    /// Name des Bildschirms, wie Windows ihn meldet. Leer oder nicht angeschlossen: der Hauptbildschirm
    pub bildschirm: String,
    /// Mit eigenem Server? None: noch nicht gefragt. Adresse und Zugang gehoeren nie in diese Datei.
    pub server: Option<bool>,
}

/// Hintergruende, die von sich aus still und dunkel sind. Der erste ist die Vorgabe im schlichten Stil.
pub const RUHIG: [&str; 6] = ["anthrazit", "verlauf", "seide", "schichten", "horizont", "sterne"];
/// Was beim Zeichnen gilt: `stil` „schlicht“ nimmt Leuchten und Bewegung im Grund weg, `bewegung` 0 haelt alles an.
/// Gespeichert bleibt, was eingestellt ist. So kommt man ohne Verlust zurueck.
pub fn wirksam(look: &mut Felder) {
    let schlicht = look.get("stil").and_then(Value::as_str) == Some("schlicht");
    let still = look.get("bewegung").and_then(Value::as_f64).is_some_and(|b| b < 1.0);
    let mut hoechstens = |felder: &[(&str, f64)]| {
        for (k, h) in felder {
            if look.get(*k).and_then(Value::as_f64).is_some_and(|z| z > *h) {
                look.insert(k.to_string(), (*h).into());
            }
        }
    };
    if schlicht {
        hoechstens(&[("plasma", 0.0), ("zeigerlicht", 0.0), ("roehre", 0.0), ("schein", 10.0), ("brechung", 10.0), ("hg_tempo", 0.0)]);
    }
    if still {
        hoechstens(&[("hg_tempo", 0.0), ("zeigerlicht", 0.0)]);
    }
    let laut = look.get("hintergrund").and_then(Value::as_str).is_some_and(|h| !RUHIG.contains(&h) && !h.starts_with("eigen-"));
    if schlicht && laut {
        look.insert("hintergrund".into(), RUHIG[0].into());
    }
}
/// Das Objekt unter `name`; steht dort etwas anderes oder nichts, ein leeres
fn objekt<'a>(f: &'a mut Felder, name: &str) -> &'a mut Felder {
    let v = f.entry(name).or_insert_with(|| json!({}));
    if !v.is_object() {
        *v = json!({});
    }
    v.as_object_mut().unwrap()
}

pub fn lesen(ordner: &Path) -> Result<Gemeinsam, Fehler> {
    let f = json_lesen(&ordner.join(DATEI))?;
    match ["aussehen", "apps"].iter().find(|k| f.get(**k).is_some_and(|v| !v.is_object())) {
        Some(k) => Err(Fehler::Unlesbar(format!("„{k}“ ist nicht so aufgebaut, wie es sein muss"))),
        None => Ok(Gemeinsam(f)),
    }
}
/// Einmal je Sekunde vergleichen. Erst den Stempel holen, dann lesen: So geht keine Aenderung verloren.
pub fn stempel(ordner: &Path) -> Stempel {
    stempel_von(&ordner.join(DATEI))
}
/// Frisch lesen, aendern, in einem Rutsch ersetzen. Die Fassung davor bleibt als Sicherung liegen.
/// `anlegen`: Fehlt die Datei auch jetzt noch, entsteht sie mit diesem Look. Aendert `f` nichts, wird nichts geschrieben.
pub fn aendern(ordner: &Path, anlegen: Option<&Felder>, f: impl FnOnce(&mut Gemeinsam)) -> Result<Gemeinsam, Fehler> {
    let _allein = Sperre::nehmen(ordner)?;
    let p = ordner.join(DATEI);
    let alt = match (lesen(ordner), anlegen) {
        (Ok(g), _) => Some(g),
        (Err(Fehler::Fehlt), Some(_)) => None,
        (Err(e), _) => return Err(e),
    };
    let mut neu = alt.clone().unwrap_or_else(|| Gemeinsam::neu(anlegen.unwrap_or(&Felder::new())));
    f(&mut neu);
    if alt.as_ref() == Some(&neu) {
        return Ok(neu);
    }
    if alt.is_some() {
        // Eben gelesen, also heil. Die Datei selbst bleibt dabei an ihrem Platz, andere lesen sie ohne Sperre.
        geduldig(|| std::fs::copy(&p, ordner.join(SICHERUNG))).map_err(|e| Fehler::Schreiben(e.to_string()))?;
    }
    json_schreiben(&p, &neu.0)?;
    Ok(neu)
}

// ---------- Steckbriefe ----------
/// Nur das Programm selbst, und erst, wenn es sich nach `gemeinsam.json` richtet. Steht dasselbe schon da, bleibt die Datei.
pub fn steckbrief_schreiben(ordner: &Path, kennung: &str, brief: &Felder) -> Result<(), Fehler> {
    let p = app_datei(ordner, kennung, "json")?;
    let _allein = Sperre::nehmen(ordner)?;
    match json_lesen(&p) {
        Ok(da) if da == *brief => Ok(()),
        Err(Fehler::Belegt) => Err(Fehler::Belegt),
        _ => json_schreiben(&p, brief),
    }
}
/// Kennung und Steckbrief aller Programme, die mitmachen. Was sich nicht lesen laesst, fehlt.
pub fn steckbriefe(ordner: &Path) -> Vec<(String, Felder)> {
    briefe(ordner).into_iter().filter_map(|(k, p)| Some((k, json_lesen(&p).ok()?))).collect()
}
/// Aendert sich, sobald ein Steckbrief dazukommt, geht oder neu geschrieben wird
pub fn steckbriefe_stempel(ordner: &Path) -> Vec<(String, Stempel)> {
    briefe(ordner).into_iter().map(|(k, p)| (k, stempel_von(&p))).collect()
}
fn briefe(ordner: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<_> = std::fs::read_dir(ordner.join("apps"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let k = n.strip_suffix(".json").filter(|k| !k.ends_with(".wunsch") && kennung_gut(k))?;
            Some((k.to_string(), e.path()))
        })
        .collect();
    v.sort();
    v
}

// ---------- Wuensche ----------
/// Lunox OS: Diese Schalter soll das Programm umstellen. Kommt zu dem dazu, was noch offen ist; der neuere Wert gilt.
pub fn wuenschen(ordner: &Path, kennung: &str, werte: &Felder) -> Result<(), Fehler> {
    let p = app_datei(ordner, kennung, "wunsch.json")?;
    let _allein = Sperre::nehmen(ordner)?;
    let mut da = match json_lesen(&p) {
        Err(Fehler::Belegt) => return Err(Fehler::Belegt),
        r => r.unwrap_or_default(),
    };
    da.insert("fassung".into(), FASSUNG.into());
    objekt(&mut da, "werte").extend(werte.clone());
    json_schreiben(&p, &da)
}
/// Das Programm: Was ist offen? Jeden Wert selbst pruefen, uebernehmen, sichern und erst dann `wunsch_erledigt`.
pub fn wunsch(ordner: &Path, kennung: &str) -> Result<Felder, Fehler> {
    match json_lesen(&app_datei(ordner, kennung, "wunsch.json")?) {
        Ok(mut f) => Ok(std::mem::take(objekt(&mut f, "werte"))),
        Err(Fehler::Fehlt) => Ok(Felder::new()),
        Err(e) => Err(e),
    }
}
pub fn wunsch_stempel(ordner: &Path, kennung: &str) -> Stempel {
    stempel_von(&app_datei(ordner, kennung, "wunsch.json").ok()?)
}
/// Nimmt weg, was gelesen wurde. Ein Wunsch, der inzwischen dazukam oder anders lautet, bleibt offen.
pub fn wunsch_erledigt(ordner: &Path, kennung: &str, gelesen: &Felder) -> Result<(), Fehler> {
    let p = app_datei(ordner, kennung, "wunsch.json")?;
    let _allein = Sperre::nehmen(ordner)?;
    let mut da = match json_lesen(&p) {
        Ok(f) => f,
        Err(Fehler::Fehlt) => return Ok(()),
        Err(e) => return Err(e),
    };
    let werte = objekt(&mut da, "werte");
    werte.retain(|k, v| gelesen.get(k) != Some(v));
    if werte.is_empty() {
        geduldig(|| std::fs::remove_file(&p)).map_err(|e| Fehler::Schreiben(e.to_string()))
    } else {
        json_schreiben(&p, &da)
    }
}

// ---------- Dateien ----------
fn kennung_gut(k: &str) -> bool {
    (1..=60).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn app_datei(ordner: &Path, kennung: &str, endung: &str) -> Result<PathBuf, Fehler> {
    if !kennung_gut(kennung) {
        return Err(Fehler::Schreiben(format!("„{kennung}“ geht nicht als Kennung")));
    }
    Ok(ordner.join("apps").join(format!("{kennung}.{endung}")))
}
fn stempel_von(p: &Path) -> Stempel {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}
fn gesperrt(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(5 | 32 | 33))
}
/// Virenschutz und Sicherungsprogramme halten Dateien gern einen Augenblick fest
fn geduldig<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..5 {
        match f() {
            Err(e) if gesperrt(&e) => std::thread::sleep(Duration::from_millis(30)),
            r => return r,
        }
    }
    f()
}
fn json_lesen(p: &Path) -> Result<Felder, Fehler> {
    let b = geduldig(|| std::fs::read(p)).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Fehler::Fehlt,
        _ if gesperrt(&e) => Fehler::Belegt,
        _ => Fehler::Unlesbar(e.to_string()),
    })?;
    // Von Hand gespeicherte Dateien fangen manchmal mit einer Marke an
    match serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)) {
        Ok(Value::Object(f)) => Ok(f),
        Ok(_) => Err(Fehler::Unlesbar("kein Objekt".into())),
        Err(e) => Err(Fehler::Unlesbar(e.to_string())),
    }
}
/// Erst daneben schreiben, dann darueberlegen: Ein Absturz hinterlaesst nie eine halbe Datei
fn json_schreiben(p: &Path, f: &Felder) -> Result<(), Fehler> {
    let neu = p.with_extension("neu");
    let r = (|| {
        std::fs::create_dir_all(p.parent().unwrap_or(p))?;
        let mut d = std::fs::File::create(&neu)?;
        d.write_all(&serde_json::to_vec_pretty(f)?)?;
        d.sync_all()?;
        drop(d);
        geduldig(|| std::fs::rename(&neu, p))
    })();
    r.map_err(|e| {
        let _ = std::fs::remove_file(&neu);
        Fehler::Schreiben(e.to_string())
    })
}

/// Solange es sie gibt, schreibt kein anderes Lunox-Programm in diesen Ordner
struct Sperre(HANDLE);
impl Sperre {
    fn nehmen(wo: &Path) -> Result<Self, Fehler> {
        // Pruefungen in anderen Ordnern halten die echten Programme nicht auf
        let klein = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.into()).to_string_lossy().to_lowercase();
        let hier = klein(wo);
        let name = if ordner(None).is_some_and(|o| klein(&o) == hier) {
            "Local\\Lunox-Gemeinsam".to_string()
        } else {
            format!("Local\\Lunox-Gemeinsam-{:x}", hier.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)))
        };
        unsafe {
            // Nur diese beiden Rechte: Mehr gibt es nicht, wenn das andere Programm als Administrator laeuft
            let h = CreateMutexExW(None, &HSTRING::from(name), 0, SYNCHRONIZATION_SYNCHRONIZE.0 | MUTEX_MODIFY_STATE.0).map_err(|e| Fehler::Schreiben(e.message()))?;
            match WaitForSingleObject(h, GEDULD.as_millis() as u32) {
                // WAIT_ABANDONED: Das andere Programm ist mittendrin zugegangen. Halbe Dateien gibt es trotzdem nicht.
                WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(h)),
                _ => {
                    let _ = CloseHandle(h);
                    Err(Fehler::Belegt)
                }
            }
        }
    }
}
impl Drop for Sperre {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ort(PathBuf);
    impl Ort {
        fn neu(n: &str) -> Self {
            let o = std::env::temp_dir().join(format!("lunox-gemeinsam-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&o);
            Self(o)
        }
        fn datei(&self, t: &str) {
            std::fs::create_dir_all(&self.0).unwrap();
            std::fs::write(self.0.join(DATEI), t).unwrap();
        }
        fn roh(&self) -> Vec<u8> {
            std::fs::read(self.0.join(DATEI)).unwrap()
        }
    }
    impl Drop for Ort {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn f(v: Value) -> Felder {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn der_ordner_haengt_am_schalter() {
        assert_eq!(ordner(Some(Path::new("C:\\X Y"))).unwrap(), Path::new("C:\\X Y\\Lunox"));
        let echt = ordner(None).unwrap();
        assert!(echt.ends_with("Lunox") && echt.parent().unwrap() == Path::new(&std::env::var_os("APPDATA").unwrap()));
    }
    #[test]
    fn anlegen_nur_wenn_sie_fehlt() {
        let o = Ort::neu("anlegen");
        assert_eq!(lesen(&o.0), Err(Fehler::Fehlt));
        assert_eq!(stempel(&o.0), None);
        assert_eq!(aendern(&o.0, None, |g| g.folgen("A", true)), Err(Fehler::Fehlt));
        assert!(!o.0.join(DATEI).exists());
        let g = aendern(&o.0, Some(&f(json!({ "hell": true }))), |g| g.folgen("A", true)).unwrap();
        assert_eq!((g.folgt("A"), g.folgt("B"), g.aussehen().unwrap()["hell"].clone()), (Some(true), None, json!(true)));
        // Beim zweiten Mal gibt es sie schon, ihr Look bleibt
        let g = aendern(&o.0, Some(&f(json!({ "hell": false }))), |g| g.folgen("B", false)).unwrap();
        assert_eq!((g.aussehen().unwrap()["hell"].clone(), g.folgt("B")), (json!(true), Some(false)));
        assert_eq!(lesen(&o.0).unwrap(), g);
    }
    #[test]
    fn einrichtung_neben_allem_anderen() {
        let o = Ort::neu("einrichtung");
        o.datei(r#"{"fassung":1,"aussehen":{"hell":true},"apps":{},"einrichtung":{"fertig":"ja","server":3,"spaeter":1}}"#);
        assert_eq!(lesen(&o.0).unwrap().einrichtung(), Einrichtung::default());
        let e = Einrichtung { fertig: true, bildschirm: "\\\\.\\DISPLAY2".into(), server: Some(false) };
        assert_eq!(aendern(&o.0, None, |g| g.einrichten(&e)).unwrap().einrichtung(), e);
        let g = aendern(&o.0, None, |g| g.einrichten(&Einrichtung { server: None, ..e.clone() })).unwrap();
        assert_eq!((g.einrichtung().server, g.0["einrichtung"]["spaeter"].clone(), g.0["aussehen"].clone()), (None, json!(1), json!({ "hell": true })));
    }
    #[test]
    fn schlicht_und_still_gelten_nur_beim_zeichnen() {
        let auf = |v: Value| {
            let mut f = f(v);
            wirksam(&mut f);
            Value::Object(f)
        };
        let laut = json!({"stil":"glas","hintergrund":"rauchrot","plasma":50.0,"schein":5.0,"hg_tempo":50.0,"zeigerlicht":50.0,"bewegung":50.0});
        assert_eq!(auf(laut.clone()), laut);
        let mut x = laut.clone();
        x["stil"] = json!("schlicht");
        assert_eq!(auf(x.clone()), json!({"stil":"schlicht","hintergrund":"anthrazit","plasma":0.0,"schein":5.0,"hg_tempo":0.0,"zeigerlicht":0.0,"bewegung":50.0}));
        for bleibt in ["seide", "eigen-12"] {
            x["hintergrund"] = json!(bleibt);
            assert_eq!(auf(x.clone())["hintergrund"], json!(bleibt));
        }
        let mut x = laut;
        x["bewegung"] = json!(0);
        let y = auf(x);
        assert_eq!((y["hg_tempo"].clone(), y["zeigerlicht"].clone(), y["plasma"].clone(), y["hintergrund"].clone()), (json!(0.0), json!(0.0), json!(50.0), json!("rauchrot")));
    }
    #[test]
    fn fremdes_bleibt_und_die_letzte_fassung_auch() {
        let o = Ort::neu("fremd");
        let vorher = r#"{"fassung":1,"neu_in_2027":[1,2],"aussehen":{"hell":false,"glitzer":7},"apps":{"X":{"folgt":true,"ausnahmen":{"hell":true},"mehr":1}}}"#;
        o.datei(vorher);
        let g = aendern(&o.0, None, |g| {
            g.feld("hell", json!(true));
            g.folgen("Y", true);
            g.ausnahme("X", "farbton", Some(json!(12.5)));
        })
        .unwrap();
        let v = Value::Object(g.0.clone());
        assert_eq!(v, json!({"fassung":1,"neu_in_2027":[1,2],"aussehen":{"hell":true,"glitzer":7},"apps":{"X":{"folgt":true,"ausnahmen":{"hell":true,"farbton":12.5},"mehr":1},"Y":{"folgt":true}}}));
        assert_eq!(std::fs::read_to_string(o.0.join(SICHERUNG)).unwrap(), vorher);
        assert!(!o.0.join("gemeinsam.neu").exists());
        // Nichts Neues: nichts geschrieben
        let (roh, st) = (o.roh(), stempel(&o.0));
        aendern(&o.0, None, |g| {
            g.feld("hell", json!(true));
            g.ausnahme("X", "gibt_es_nicht", None);
            g.ausnahmen_weg("Z");
        })
        .unwrap();
        assert_eq!((o.roh(), stempel(&o.0)), (roh, st));
    }
    #[test]
    fn unlesbares_wird_nie_ueberschrieben() {
        let o = Ort::neu("kaputt");
        for t in ["", "{\"aussehen\":{", "[]", "{\"aussehen\":3}", "{\"apps\":[]}"] {
            o.datei(t);
            assert!(matches!(lesen(&o.0), Err(Fehler::Unlesbar(_))), "{t}");
            assert!(matches!(aendern(&o.0, Some(&Felder::new()), |g| g.folgen("A", true)), Err(Fehler::Unlesbar(_))));
            assert_eq!(o.roh(), t.as_bytes());
            assert!(!o.0.join(SICHERUNG).exists());
        }
        // Mit Marke am Anfang geht es
        o.datei("\u{feff}{\"aussehen\":{\"hell\":true}}");
        assert!(lesen(&o.0).is_ok());
        // Gerade festgehalten ist etwas anderes als kaputt
        use std::os::windows::fs::OpenOptionsExt;
        let zu = std::fs::OpenOptions::new().read(true).share_mode(0).open(o.0.join(DATEI)).unwrap();
        assert_eq!(lesen(&o.0), Err(Fehler::Belegt));
        drop(zu);
    }
    #[test]
    fn ausnahme_vor_gemeinsam_vor_vorgabe() {
        let g = Gemeinsam(f(json!({"aussehen":{"hell":true,"ecken":100,"schein":"viel","hintergrund":"mond"},"apps":{"A":{"ausnahmen":{"ecken":10,"hell":1}},"B":7}})));
        let vor = f(json!({"hell":false,"ecken":50.0,"schein":50.0,"hintergrund":"rauchrot","relief_licht":25.0}));
        // Falsche Art zaehlt nicht: dann das Naechste in der Reihe
        assert_eq!(g.look("A", &vor), f(json!({"hell":true,"ecken":10,"schein":50.0,"hintergrund":"mond","relief_licht":25.0})));
        assert_eq!(g.look("B", &vor), g.look_fuer_alle(&vor));
        assert_eq!(g.look_fuer_alle(&vor)["ecken"], json!(100));
    }
    #[test]
    fn ausnahmen_nur_wo_es_abweicht() {
        let mut g = Gemeinsam(f(json!({"aussehen":{"ecken":100,"hg_staerke":82.8}})));
        assert!(gleich(&json!(100), &json!(100.0)) && gleich(&json!(82.8), &json!(82.8f32)) && !gleich(&json!(82.8), &json!(82.9)) && !gleich(&json!(1), &json!(true)));
        g.abweichen("A", "ecken", json!(100.0));
        g.abweichen("A", "hg_staerke", json!(82.8f32));
        assert!(g.ausnahmen("A").is_none());
        g.abweichen("A", "ecken", json!(40.0));
        g.abweichen("A", "hell", json!(true));
        assert_eq!(g.ausnahmen("A"), Some(&f(json!({"ecken":40.0,"hell":true}))));
        g.abweichen("A", "ecken", json!(100.0));
        assert_eq!(g.ausnahmen("A"), Some(&f(json!({"hell":true}))));
        g.ausnahmen_weg("A");
        assert_eq!(g.ausnahmen("A"), Some(&Felder::new()));
    }
    #[test]
    fn viele_zugleich_verlieren_nichts() {
        let o = Ort::neu("viele");
        std::thread::scope(|s| {
            for t in 0..6 {
                let o = &o.0;
                s.spawn(move || {
                    for i in 0..5 {
                        // Wartet das Programm zu lange, versucht es das spaeter noch einmal
                        while aendern(o, Some(&Felder::new()), |g| g.ausnahme(&format!("P{t}"), &format!("f{i}"), Some(json!(i)))) == Err(Fehler::Belegt) {}
                        assert!(lesen(o).is_ok(), "Wer nur liest, sieht immer eine ganze Datei");
                    }
                });
            }
        });
        let g = lesen(&o.0).unwrap();
        assert!((0..6).all(|t| g.ausnahmen(&format!("P{t}")).unwrap().len() == 5));
    }
    #[test]
    fn wuensche_gehen_nicht_verloren() {
        let o = Ort::neu("wunsch");
        assert_eq!((wunsch(&o.0, "A"), wunsch_stempel(&o.0, "A")), (Ok(Felder::new()), None));
        wuenschen(&o.0, "A", &f(json!({"x":true,"y":3}))).unwrap();
        wuenschen(&o.0, "A", &f(json!({"y":4,"z":"b"}))).unwrap();
        let da = wunsch(&o.0, "A").unwrap();
        assert_eq!(da, f(json!({"x":true,"y":4,"z":"b"})));
        assert!(wunsch_stempel(&o.0, "A").is_some());
        // Waehrend das Programm noch dabei ist, kommt etwas dazu und etwas lautet anders
        wuenschen(&o.0, "A", &f(json!({"y":5,"neu":1}))).unwrap();
        wunsch_erledigt(&o.0, "A", &da).unwrap();
        let rest = wunsch(&o.0, "A").unwrap();
        assert_eq!(rest, f(json!({"y":5,"neu":1})));
        wunsch_erledigt(&o.0, "A", &rest).unwrap();
        assert_eq!(wunsch_stempel(&o.0, "A"), None);
        wunsch_erledigt(&o.0, "A", &rest).unwrap();
        // Kaputt: das Programm laesst sie liegen, der naechste Wunsch faengt neu an
        std::fs::write(o.0.join("apps\\A.wunsch.json"), "{").unwrap();
        assert!(matches!(wunsch(&o.0, "A"), Err(Fehler::Unlesbar(_))));
        wuenschen(&o.0, "A", &f(json!({"x":false}))).unwrap();
        assert_eq!(wunsch(&o.0, "A").unwrap(), f(json!({"x":false})));
        assert!(wuenschen(&o.0, "..\\A", &Felder::new()).is_err());
    }
    #[test]
    fn steckbriefe_aller_programme() {
        let o = Ort::neu("briefe");
        assert!(steckbriefe(&o.0).is_empty());
        steckbrief_schreiben(&o.0, "Lunox-B", &f(json!({"name":"B"}))).unwrap();
        steckbrief_schreiben(&o.0, "Lunox-A", &f(json!({"name":"A","neu":1}))).unwrap();
        wuenschen(&o.0, "Lunox-A", &f(json!({"x":1}))).unwrap();
        std::fs::write(o.0.join("apps\\Kaputt.json"), "{").unwrap();
        let v = steckbriefe(&o.0);
        assert_eq!(v.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["Lunox-A", "Lunox-B"]);
        let st = steckbriefe_stempel(&o.0);
        steckbrief_schreiben(&o.0, "Lunox-A", &f(json!({"name":"A","neu":1}))).unwrap();
        assert_eq!(steckbriefe_stempel(&o.0), st);
        steckbrief_schreiben(&o.0, "Lunox-A", &f(json!({"name":"A","neu":22}))).unwrap();
        assert_ne!(steckbriefe_stempel(&o.0), st);
    }
}
