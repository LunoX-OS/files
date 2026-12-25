//! Kurze Einführung beim ersten Start. Vorhandene Einstellungen bekommen sie nie ungefragt (`Settings::einfuehrung`).

use crate::{relief, system, App};
use eframe::egui::{self, RichText};

const PUNKTE: [(&str, &str); 5] = [
    ("Strg+T", "neuer Tab, Strg+W schließt ihn"),
    ("Strg+K", "Befehle suchen und direkt ausführen"),
    ("Strg+F", "im Ordner suchen"),
    ("Leertaste", "Datei ansehen, ohne sie zu öffnen"),
    ("F11", "Vollbild ohne Taskleiste"),
];

impl App {
    pub fn intro_ui(&mut self, ctx: &egui::Context) {
        if !self.settings.einfuehrung || self.secondary || self.picker.is_some() {
            return;
        }
        let installiert = system::running_installed();
        let (mut fertig, mut installieren, mut einstellungen) = (false, false, false);
        egui::Window::new(concat!("Willkommen bei ", flink_core::app_name!()))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label("Dein Explorer mit Tabs, zwei Hälften und schneller Suche.");
                egui::Grid::new("einfuehrung").spacing([16.0, 6.0]).show(ui, |ui| {
                    for (taste, was) in PUNKTE {
                        ui.strong(taste);
                        ui.label(was);
                        ui.end_row();
                    }
                });
                ui.label(RichText::new("Ob Ordner und Win+E hier landen, entscheidest du in den Einstellungen (Zahnrad). Dort stellst du es auch wieder zurück.").weak().small());
                ui.horizontal(|ui| {
                    fertig = relief::knopf(ui, "Los geht's", true).clicked();
                    if installiert {
                        einstellungen = relief::knopf(ui, "Einstellungen öffnen", false).clicked();
                    } else {
                        installieren = relief::knopf(ui, "Auf diesem PC installieren", false).clicked();
                    }
                });
            });
        if !(fertig || installieren || einstellungen) {
            return;
        }
        self.settings.einfuehrung = false;
        self.save_settings(true);
        if einstellungen {
            self.open_sys_panel();
        }
        if installieren {
            // Die Installation beendet dieses Fenster selbst und startet danach die installierte Fassung
            if let Err(e) = std::env::current_exe().and_then(|e| std::process::Command::new(e).args(["--install", "zeigen"]).spawn()) {
                self.tab().flash(format!("Installieren ging nicht: {e}"));
            }
        }
    }
}
