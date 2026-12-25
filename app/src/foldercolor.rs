//! Ordnerfarben (`%APPDATA%\flink\ordnerfarben.json`) und die Auswahl dafür.

use egui::Color32;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Index 0 ist das normale Windows-Gelb, alle anderen färben das Ordnersymbol ein.
pub const COLORS: [(&str, [u8; 3]); 9] = [
    ("Standard", [244, 196, 80]),
    ("Rot", [232, 84, 84]),
    ("Orange", [245, 138, 46]),
    ("Grün", [88, 186, 104]),
    ("Türkis", [42, 188, 180]),
    ("Blau", [72, 146, 244]),
    ("Lila", [154, 108, 230]),
    ("Pink", [236, 100, 168]),
    ("Grau", [142, 150, 162]),
];

#[derive(Default)]
pub struct FolderColors {
    map: BTreeMap<String, u8>,
}

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn file() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(flink_core::name::DATA).join("ordnerfarben.json"))
}

impl FolderColors {
    pub fn load() -> FolderColors {
        let map = file()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default();
        FolderColors { map }
    }

    fn save(&self) {
        let Some(f) = file() else { return };
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(data) = serde_json::to_vec_pretty(&self.map) {
            let tmp = f.with_extension("tmp");
            if std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, &f).is_ok() {
                crate::shellhost::announce_colors();
            }
        }
    }

    pub fn get(&self, p: &Path) -> u8 {
        if self.map.is_empty() {
            return 0;
        }
        self.map.get(&key(p)).copied().filter(|&c| (c as usize) < COLORS.len()).unwrap_or(0)
    }

    pub fn set(&mut self, paths: &[PathBuf], color: u8) {
        // Vorher frisch lesen: andere Flink-Fenster speichern in dieselbe Datei
        self.map = FolderColors::load().map;
        for p in paths {
            if color == 0 {
                self.map.remove(&key(p));
            } else {
                self.map.insert(key(p), color);
            }
        }
        self.save();
    }

    /// Neu lesen, was ein anderes Fenster gespeichert hat.
    pub fn reload(&mut self) {
        self.map = FolderColors::load().map;
    }

    /// Hat dieser Ordner oder etwas darin eine Farbe?
    pub fn concerns(&self, p: &Path) -> bool {
        let a = key(p);
        let inner = format!("{a}\\");
        self.map.keys().any(|k| *k == a || k.starts_with(&inner))
    }

    /// Ordner umbenannt oder verschoben: Farbe (auch die der Unterordner) wandert mit.
    pub fn moved(&mut self, pairs: &[(PathBuf, PathBuf)]) {
        if !pairs.iter().any(|(from, _)| self.concerns(from)) {
            return;
        }
        // Frisch lesen, damit Änderungen aus anderen Fenstern nicht überschrieben werden
        self.reload();
        if self.rekey(pairs) {
            self.save();
        }
    }

    fn rekey(&mut self, pairs: &[(PathBuf, PathBuf)]) -> bool {
        let mut changed = false;
        for (from, to) in pairs {
            let (a, b) = (key(from), key(to));
            if a == b {
                continue;
            }
            let inner = format!("{a}\\");
            let hits: Vec<String> = self.map.keys().filter(|k| **k == a || k.starts_with(&inner)).cloned().collect();
            for k in hits {
                if let Some(c) = self.map.remove(&k) {
                    self.map.insert(format!("{b}{}", &k[a.len()..]), c);
                    changed = true;
                }
            }
        }
        changed
    }
}

/// Farbton eines Ordners, `None` beim normalen Gelb.
pub fn rgb(color: u8) -> Option<Color32> {
    COLORS.get(color as usize).filter(|_| color != 0).map(|(_, [r, g, b])| Color32::from_rgb(*r, *g, *b))
}

/// Kleine Farbauswahl an der Mausposition. `Some(Some(c))` = gewählt, `Some(None)` = schließen.
pub fn picker(ctx: &egui::Context, at: egui::Pos2) -> Option<Option<u8>> {
    let mut result = None;
    let area = egui::Area::new(egui::Id::NULL.with("ordnerfarbe"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(egui::RichText::new("Ordnerfarbe").size(12.0).weak());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (i, (name, [r, g, b])) in COLORS.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
                        let radius = if resp.hovered() { 12.0 } else { 9.5 };
                        ui.painter().circle_filled(rect.center(), radius, Color32::from_rgb(*r, *g, *b));
                        if resp.on_hover_text(*name).clicked() {
                            result = Some(Some(i as u8));
                        }
                    }
                });
            });
        });
    let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
    if result.is_none() && (outside || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))) {
        result = Some(None);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_follows_move_and_back() {
        let mut c = FolderColors::default();
        c.map.insert(key(Path::new("C:\\A\\Bunt")), 3);
        c.map.insert(key(Path::new("C:\\A\\Bunt\\Innen")), 5);
        c.map.insert(key(Path::new("C:\\A\\Bunter")), 1);
        let (from, to) = (PathBuf::from("C:\\A\\Bunt"), PathBuf::from("D:\\B\\Bunt"));
        assert!(c.concerns(Path::new("C:\\A")) && !c.concerns(&to));
        assert!(c.rekey(&[(from.clone(), to.clone())]));
        assert_eq!((c.get(&from), c.get(&to), c.get(&to.join("Innen")), c.get(Path::new("C:\\A\\Bunter"))), (0, 3, 5, 1));
        assert!(c.rekey(&[(to.clone(), from.clone())]));
        assert_eq!((c.get(&from), c.get(&to)), (3, 0));
    }
}
