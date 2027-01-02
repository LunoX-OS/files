#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod chrome;
mod devshot;
mod fassung;
mod foldercolor;
mod grafik;
mod gemeinsam;
mod dirsize;
mod gitstat;
mod palette;
mod explorer;
mod picker;
mod forward;
mod grund;
mod jahreszeit;
mod look_grund;
mod looks;
mod icons;
mod intro;
mod look;
mod neu;
mod keys;
mod ops;
mod places;
mod preview;
mod relief;
mod search;
mod settings;
mod shellhost;
mod shellui;
mod sys;
mod system;
mod tab;
mod theme;
mod titlebar;
mod tray;
mod view;

use chrome::{SideAct, TabAct, ToolAct};
use eframe::egui;
use egui::Key;
use flink_core::{FolderCache, Status};
use settings::Settings;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tab::{Rename, Tab};
use view::{ListCtx, accent};

pub struct Pane {
    pub tabs: Vec<Tab>,
    pub active: usize,
}

pub struct App {
    closed: Vec<settings::TabState>,
    recent: Vec<PathBuf>,
    last_pins: Instant,
    secondary: bool,
    picker: Option<picker::Picker>,
    pub panes: Vec<Pane>,
    pub active_pane: usize,
    pub settings: Settings,
    saved_json: String,
    /// Gemeinsames Aussehen aller Lunox-Programme.
    shared: look::Stand,
    /// Zuletzt gemeldete Schalter (Steckbrief für Lunox OS).
    card: Option<[bool; 3]>,
    /// Neue Fassung, vom Laufwerks-Faden gefunden.
    update: Arc<Mutex<Option<fassung::Fassung>>>,
    /// Mit dem Setup installiert, Hauptfenster: nur dann wird nach neuen Versionen gefragt.
    neu_moeglich: bool,
    neu_antwort: Arc<Mutex<Option<String>>>,
    /// Übergabe läuft: ab hier gehören die Einstellungen der neuen Fassung.
    handover: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// Nach einem Wechsel: Nummer der alten Fassung, bis sie zu Ende ist.
    after: Option<u32>,
    frames: u32,
    pub cache: FolderCache,
    places: Vec<(&'static str, PathBuf)>,
    drives: Arc<Mutex<Vec<sys::Drive>>>,
    pub clipboard: Option<(Vec<PathBuf>, bool)>,
    /// Ausgeschnittene Pfade laut Windows-Zwischenablage (klein) und deren Änderungszähler.
    cut_set: std::collections::HashSet<String>,
    cut_seq: u32,
    pub colors: foldercolor::FolderColors,
    /// Abgelegte Ordner mit Farbe, die Windows noch verschiebt (alt, neu, seit wann).
    pub color_moves: Vec<(PathBuf, PathBuf, Instant)>,
    /// Offene Farbauswahl: Ordner und Stelle.
    pub color_pick: Option<(Vec<PathBuf>, egui::Pos2)>,
    /// Namen vor einem Windows-Hintergrundmenü, um mit „Neu“ Angelegtes gleich umzubenennen.
    pub before_menu: Option<(PathBuf, std::collections::HashSet<String>)>,
    pub new_watch: Option<(PathBuf, std::collections::HashSet<String>, Instant)>,
    pub undo: Vec<ops::Undo>,
    pub focus_filter: bool,
    last_save: Instant,
    title: String,
    pub waker: flink_core::Waker,
    window_rect: Option<egui::Rect>,
    /// Innengröße in Bildpunkten, auf die das Fenster beim Start verkleinert wurde, und Bildpunkte je Punkt.
    eingepasst: Option<[f32; 2]>,
    punkt: f32,
    /// Strg+V in diesem Bild (von der Fenster-Unterklasse gemeldet).
    pub paste_key: bool,
    pane_rects: [egui::Rect; 2],
    pub icons: icons::Icons,
    pub sizes: dirsize::DirSizes,
    /// Merkt, für welche Ansicht die Ordnergrößen zuletzt bestellt wurden.
    sizes_key: u64,
    dir_sort_at: Instant,
    /// Zuletzt an egui übergebener Oberflächen-Maßstab (erkennt Änderungen per Menü oder Strg+Plus/Minus).
    scale_applied: f32,
    preview: preview::Preview,
    pub search: search::Search,
    /// Einstellungsfenster (Paket 8) offen, mit dem zuletzt gelesenen Stand der Schalter.
    sys_panel: Option<SysPanel>,
    /// Fortschritt laufender Kopier-/Verschiebe-Aufträge je Hälfte (Linie am Tab).
    pub job_progress: [Option<f32>; 2],
    git: gitstat::Git,
    palette: palette::Palette,
    /// Hauptfenster (für die eigenen Fensterknöpfe) und Logo oben links.
    hwnd: Option<isize>,
    logo: egui::TextureHandle,
    /// Das X im Schriftzug, für dunkel und hell.
    logo_x: [egui::TextureHandle; 2],
}

/// Stand der System-Schalter, gelesen beim Öffnen des Einstellungsfensters.
struct SysPanel {
    autostart: bool,
    folders: bool,
    msg: Option<String>,
}

/// Merker im Menü „Ansicht und Layout“: Es zeigt gerade nur die Regler der Knöpfe.
fn regler_seite() -> egui::Id {
    egui::Id::unique("regler_seite")
}

/// Aussehen anwenden: im Look „Lunox" der gemeinsame Look, falls es einen gibt, sonst das eigene.
fn apply_look(ctx: &egui::Context, s: &Settings, shared: &look::Stand) {
    let l = shared_look(s, shared);
    let polar = theme::look() == theme::LUNOX && l.map_or(s.polar, |l| l.stil == "polar");
    let hell = l.map_or(s.light, |l| l.hell);
    let fertig = if polar { theme::fertig_nr(l.map_or(s.fertig.as_str(), |l| l.fertig)) } else { 0 };
    let farbton = l.map_or(theme::GRUNDTON[fertig], |l| l.farbton);
    let (unix, stunde) = (sys::unix(), sys::stunde());
    let mut g = l.map_or(grund::Werte::NORMAL, |l| l.grund);
    let mut zeit = None;
    if polar {
        g = grund::Werte { bild: grund::POLAR, ecken: 56.0, ..grund::Werte::NORMAL };
        let name = l.map_or(s.jahreszeit.as_str(), |l| l.jahreszeit);
        let bewegt = s.bewegt && l.is_none_or(|l| l.bewegung >= 1.0 && l.hg_tempo > 0.0);
        zeit = jahreszeit::art(name, sys::monat()).map(|a| (a, bewegt));
    }
    let grad = l.map_or_else(|| theme::hue_of((s.accent as usize).min(theme::ACCENTS.len() - 1)), |l| l.farbton);
    // Ein anderer Look: Farben und Hintergrund wechseln zusammen, sobald sein Bild gerechnet ist
    let neu = theme::neu_wunsch(fertig, hell, farbton, unix, stunde);
    if grund::an() && !grund::bereit(ctx, &g, grad, hell, theme::stand_fuer(fertig, unix), neu) {
        return;
    }
    theme::set_polar(polar);
    theme::set_fertig(fertig, hell, farbton, unix, stunde);
    theme::apply(ctx, hell, s.accent, l.map(|l| (l.farbton - theme::GRUNDTON[fertig]).rem_euclid(360.0)));
    relief::setzen(l.map_or_else(|| own_relief(s), |l| l.relief));
    // `bewegung` 0: nichts blendet oder gleitet
    let ruhe = if l.is_some_and(|l| l.bewegung < 1.0) { 0.0 } else { egui::Style::default().animation_time };
    ctx.global_style_mut(|s| s.animation_time = ruhe);
    grund::jahreszeit(zeit);
    grund::setzen(g, grad);
}

/// Vergrößerung aus der gemeinsamen Größe aller Lunox-Programme, 1.0 ohne.
fn gemeinsame_groesse(s: &Settings, shared: &look::Stand) -> f32 {
    shared_look(s, shared).map_or(1.0, |l| l.groesse / 100.0)
}

fn own_relief(s: &Settings) -> relief::Werte {
    let v = |x: f32| x.clamp(0.0, 100.0);
    relief::Werte { tiefe: v(s.relief), glanz: v(s.relief_glanz), licht: v(s.relief_licht), ecken: v(s.relief_ecken) }
}

fn shared_look(s: &Settings, shared: &look::Stand) -> Option<look::Look> {
    shared.look().filter(|_| s.look == theme::LUNOX)
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, file: &str, front: bool| {
        if let Ok(bytes) = std::fs::read(format!("C:\\Windows\\Fonts\\{file}")) {
            fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            let fam = fonts.families.entry(egui::FontFamily::Proportional).or_default();
            if front {
                fam.insert(0, name.to_owned());
            } else {
                fam.push(name.to_owned());
            }
        }
    };
    add("segoe", "segoeui.ttf", true);
    // Geist wie in den anderen Lunox-Programmen, liegt in der exe; Segoe ergänzt fehlende Zeichen
    fonts.font_data.insert("geist".into(), Arc::new(egui::FontData::from_static(include_bytes!("../res/schrift/Geist-Latin.ttf"))));
    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "geist".into());
    let mut add = |name: &str, file: &str, _front: bool| {
        if let Ok(bytes) = std::fs::read(format!("C:\\Windows\\Fonts\\{file}")) {
            fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.entry(egui::FontFamily::Proportional).or_default().push(name.to_owned());
        }
    };
    add("segoe-symbol", "seguisym.ttf", false);
    // Halbfett für Überschriften und den gewählten Tab; fehlt die Datei, gilt die normale Schrift
    let mut semi = vec!["geist-semibold".to_owned()];
    let mut geist = egui::FontData::from_static(include_bytes!("../res/schrift/Geist-Latin.ttf"));
    geist.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 600.0)]);
    fonts.font_data.insert("geist-semibold".into(), Arc::new(geist));
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\seguisb.ttf") {
        fonts.font_data.insert("segoe-semibold".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
        semi.push("segoe-semibold".to_owned());
    }
    semi.extend(fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(egui::FontFamily::Name("semibold".into()), semi);
    ctx.set_fonts(fonts);
    ctx.global_style_mut(|s| {
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
    });
}

fn png(ctx: &egui::Context, bytes: &[u8]) -> egui::TextureHandle {
    let img = eframe::icon_data::from_png_bytes(bytes).unwrap_or_default();
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.rgba);
    let opts = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
    ctx.load_texture("logo", ci, opts)
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| PathBuf::from("C:\\"))
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, settings: Settings, secondary: bool, picker: Option<picker::Picker>, after: Option<u32>) -> App {
        let ctx = cc.egui_ctx.clone();
        // Sonst verpufft ein Klick, wenn die Taste länger als 0,8 s unten war oder die Maus dabei etwas rutscht
        ctx.options_mut(|o| {
            o.input_options.max_click_duration = f64::INFINITY;
            o.input_options.max_click_dist = 12.0;
        });
        setup_fonts(&ctx);
        theme::set_look(settings.look);
        let shared = look::Stand::laden();
        // Wurde schon in Lunox OS eingerichtet, wird nicht noch einmal gefragt
        let mut settings = settings;
        settings.einfuehrung &= !shared.eingerichtet();
        apply_look(&ctx, &settings, &shared);
        let waker: flink_core::Waker = {
            let c = ctx.clone();
            Arc::new(move || c.request_repaint())
        };
        let mut cache = FolderCache::default();
        let mut panes: Vec<Pane> = Vec::new();
        for (pi, states) in settings.panes.iter().enumerate() {
            let tabs: Vec<Tab> = states.iter().filter_map(|s| Tab::from_state(s, &mut cache, waker.clone())).collect();
            if tabs.is_empty() {
                continue;
            }
            let active = settings.active_tabs.get(pi).copied().unwrap_or(0).min(tabs.len() - 1);
            panes.push(Pane { tabs, active });
        }
        if panes.is_empty() {
            panes.push(Pane { tabs: vec![Tab::open(home_dir(), Default::default(), &mut cache, waker.clone())], active: 0 });
        }
        let mut settings = settings;
        if settings.split && panes.len() == 1 {
            let p = panes[0].tabs[0].path().to_path_buf();
            panes.push(Pane { tabs: vec![Tab::open(p, Default::default(), &mut cache, waker.clone())], active: 0 });
        }
        panes.truncate(2);
        if panes.len() < 2 {
            settings.split = false;
        }
        // Paket 6: Fenster-Unterklasse (Rechtsklickmenü, Ziehen & Ablegen, Gerätemeldungen)
        let mut shell_err = None;
        let mut hwnd = None;
        let mut eingepasst = None;
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => {
                    if let Err(e) = shellhost::install(h.hwnd.get(), &ctx) {
                        shell_err = Some(e);
                    }
                    // Paket 8: Aufträge von weiteren Starts, Symbol im Infobereich
                    if secondary {
                        tray::init_secondary(h.hwnd.get(), &ctx);
                    } else if let Err(e) = tray::start(h.hwnd.get(), &ctx, settings.tray) {
                        shell_err = Some(e);
                    } else if after.is_none() {
                        if let Err(e) = tray::set_win_e(settings.win_e) {
                            shell_err = Some(e);
                        }
                        if let Err(e) = picker::listen(settings.file_dialogs, system::folders_active()) {
                            shell_err = Some(e);
                        }
                    }
                    // eigene Titelleiste (Tabs ganz oben wie im Explorer)
                    titlebar::install(windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _));
                    eingepasst = titlebar::einpassen(windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _));
                    hwnd = Some(h.hwnd.get());
                }
                _ => shell_err = Some("kein Fenster-Handle".to_string()),
            }
        }
        let drives = Arc::new(Mutex::new(Vec::new()));
        let update = Arc::new(Mutex::new(None));
        {
            let found = update.clone();
            let d = drives.clone();
            let w = waker.clone();
            // Laufwerke: sofort bei Gerätemeldung oder geänderter Laufwerksliste, sonst alle 15 s
            std::thread::spawn(move || {
                let mut last = Instant::now() - Duration::from_secs(60);
                let mut mask = 0u32;
                let (mut shared_time, mut tick) = (look::Gesehen::default(), 0u32);
                loop {
                    // Neue Fassung: kurz nach dem Start, dann alle 30 s
                    if !secondary && tick % 60 == 10 {
                        let f = fassung::suchen();
                        let mut now = found.lock().unwrap();
                        if *now != f {
                            *now = f;
                            w();
                        }
                    }
                    tick += 1;
                    if tick % 2 == 0 && look::nachsehen(&mut shared_time, !secondary) {
                        w();
                    }
                    let m = sys::drive_mask();
                    let dev = shellhost::DEVICES_CHANGED.swap(false, std::sync::atomic::Ordering::Relaxed);
                    let changed = dev || m != mask;
                    if changed || last.elapsed() >= Duration::from_secs(15) {
                        if dev {
                            // Windows meldet das Gerät, bevor das Dateisystem bereit ist
                            std::thread::sleep(Duration::from_millis(400));
                        }
                        mask = m;
                        let v = sys::drives();
                        *d.lock().unwrap() = v;
                        if changed {
                            shellhost::DRIVES_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        w();
                        last = Instant::now();
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            });
        }
        let mut places = sys::places();
        places.extend(places::sidebar_places());
        let search_state = search::Search::new(waker.clone(), secondary);
        let neu_moeglich = !secondary && picker.is_none() && !devshot::an() && neu::mit_setup();
        let mut app = App {
            closed: Vec::new(),
            recent: Vec::new(),
            last_pins: Instant::now(),
            secondary,
            picker,
            panes,
            active_pane: 0,
            settings,
            shared,
            card: None,
            update,
            neu_moeglich,
            neu_antwort: Default::default(),
            handover: None,
            after,
            frames: 0,
            saved_json: String::new(),
            cache,
            places,
            drives,
            clipboard: None,
            cut_set: Default::default(),
            cut_seq: 0,
            colors: foldercolor::FolderColors::load(),
            color_moves: Vec::new(),
            color_pick: None,
            before_menu: None,
            new_watch: None,
            undo: Vec::new(),
            focus_filter: false,
            last_save: Instant::now(),
            title: String::new(),
            waker: waker.clone(),
            window_rect: None,
            eingepasst,
            punkt: 1.0,
            paste_key: false,
            pane_rects: [egui::Rect::NOTHING; 2],
            icons: icons::Icons::new(&ctx),
            sizes: dirsize::DirSizes::new(waker.clone()),
            sizes_key: 0,
            dir_sort_at: Instant::now(),
            scale_applied: 0.0,
            preview: preview::Preview::new(&ctx),
            search: search_state,
            sys_panel: None,
            job_progress: [None; 2],
            git: gitstat::Git::new(waker.clone()),
            palette: Default::default(),
            hwnd,
            logo: png(&ctx, include_bytes!("../res/lunox-files-64.png")),
            logo_x: [png(&ctx, include_bytes!("../res/x.png")), png(&ctx, include_bytes!("../res/x-hell.png"))],
        };
        if let Some(e) = shell_err {
            app.tab().flash(format!("Shell-Anbindung fehlt: {e}"));
        }
        app
    }

    fn preview_target(&mut self) -> Option<(PathBuf, bool, u64, u64, String)> {
        let sh = self.settings.show_hidden;
        let t = self.tab();
        let name = t.focus.clone()?;
        let pos = t.pos_of(&name, sh)?;
        let i = *t.view(sh).get(pos)?;
        let l = t.folder.listing();
        let e = l.entry(i);
        Some((t.path().join(&name), e.is_dir(), e.size, e.modified, l.ext(i).to_string()))
    }

    /// Ordnergrößen für alles bestellen, was gerade angezeigt wird (nur wenn sich die Ansicht ändert).
    fn order_dir_sizes(&mut self) {
        use std::hash::{Hash, Hasher};
        let show_hidden = self.settings.show_hidden;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (p, pane) in self.panes.iter().enumerate() {
            let t = &pane.tabs[pane.active];
            (t.path(), t.folder.revision(), t.virt.is_some(), self.search.active(p), show_hidden).hash(&mut h);
        }
        let key = h.finish() | 1;
        if key == self.sizes_key {
            return;
        }
        self.sizes_key = key;
        let mut dirs = Vec::new();
        for (p, pane) in self.panes.iter().enumerate() {
            let t = &pane.tabs[pane.active];
            if t.virt.is_some() || self.search.active(p) || dirsize::is_remote(t.path()) {
                continue;
            }
            // Direkt aus der Liste lesen: die Ansicht (`view`) kann nach einem Ordnerwechsel noch
            // zum alten Ordner gehören (dann wären die Nummern ungültig).
            let l = t.folder.listing();
            for i in l.live_indices() {
                let e = l.entry(i);
                if !show_hidden && (e.is_hidden() || e.is_system()) {
                    continue;
                }
                // Verknüpfungen (Junctions) nicht von selbst durchzählen: doppelte Dateien
                if e.is_dir() && e.attrs & 0x400 == 0 {
                    dirs.push(t.path().join(l.name(i)));
                }
            }
        }
        self.sizes.set_wanted(dirs, true);
    }

    /// Nach einem Klick auf „Größe“: berechnete Ordnergrößen einsortieren, solange die Maus noch
    /// nicht in der Liste ist. Danach bleibt die Reihenfolge stehen; neuere Größen werden nur noch
    /// in der Kopfzeile angezeigt (`size_stale`). Höchstens alle 400 ms.
    fn feed_dir_sizes_to_sort(&mut self, ctx: &egui::Context) {
        let pause = Duration::from_millis(400);
        let since = self.dir_sort_at.elapsed();
        if since < pause {
            if self.panes.iter().any(|p| p.tabs[p.active].sort.key == flink_core::SortKey::Size) {
                ctx.request_repaint_after(pause - since);
            }
            return;
        }
        let mut any = false;
        for pane in self.panes.iter_mut() {
            let t = &mut pane.tabs[pane.active];
            if t.virt.is_some() || t.folder.sort_spec().key != flink_core::SortKey::Size {
                continue;
            }
            let mut items: Vec<(u32, u64)> = Vec::new();
            {
                let l = t.folder.listing();
                for i in l.live_indices() {
                    if l.entry(i).is_dir() {
                        if let Some(info) = self.sizes.get(&t.path().join(l.name(i))) {
                            if (info.done || t.size_settling || t.size_apply) && l.dir_size(i) != info.bytes {
                                items.push((i, info.bytes));
                            }
                        }
                    }
                }
            }
            any = true;
            if t.size_settling || std::mem::take(&mut t.size_apply) {
                t.size_apply = false;
                t.size_stale = false;
                if !items.is_empty() {
                    t.folder.set_dir_sizes(&items);
                }
            } else {
                t.size_stale = t.folder.dir_sizes_reorder(&items);
            }
        }
        if any {
            self.dir_sort_at = Instant::now();
        }
    }

    fn preview_dir_size(&mut self) -> Option<u64> {
        let name = self.tab().focus.clone()?;
        let p = self.tab().path().join(name);
        self.sizes.get(&p).filter(|i| i.done).map(|i| i.bytes)
    }

    pub fn tab(&mut self) -> &mut Tab {
        let p = &mut self.panes[self.active_pane];
        &mut p.tabs[p.active]
    }

    pub fn is_light(&self) -> bool {
        shared_look(&self.settings, &self.shared).map_or(self.settings.light, |l| l.hell)
    }

    /// Aussehen umstellen. Folgt das Programm dem gemeinsamen Look, wird es dort eine Ausnahme,
    /// das eigene Aussehen bleibt gespeichert.
    fn change_look(&mut self, ctx: &egui::Context, own: impl FnOnce(&mut Settings), shared: impl FnOnce(&mut look::Look)) {
        match shared_look(&self.settings, &self.shared) {
            Some(mut l) => {
                shared(&mut l);
                self.shared.umstellen(l);
            }
            None => own(&mut self.settings),
        }
        apply_look(ctx, &self.settings, &self.shared);
    }

    pub fn set_light(&mut self, ctx: &egui::Context, on: bool) {
        self.change_look(ctx, |s| s.light = on, |l| l.hell = on);
    }

    pub fn set_accent(&mut self, ctx: &egui::Context, i: u8) {
        self.change_look(ctx, |s| s.accent = i, |l| l.farbton = theme::hue_of(i as usize));
    }

    /// Einmal: „Polarlicht“ auch dort, wo der gemeinsame Look gilt. Nur für dieses Programm, andere kennen es noch nicht.
    fn polar_einmal(&mut self, ctx: &egui::Context) {
        if self.settings.polar_gesetzt || self.secondary || self.picker.is_some() {
            return;
        }
        if let Some(l) = shared_look(&self.settings, &self.shared) {
            self.shared.umstellen(look::Look { stil: "polar", hell: false, ..l });
            apply_look(ctx, &self.settings, &self.shared);
            // erst jetzt: War die Datei beim Start kurz gesperrt, kommt es später
            self.settings.polar_gesetzt = true;
        }
    }

    /// Regler für die Knöpfe und „Wie alle".
    fn look_ui(&mut self, ui: &mut egui::Ui) {
        if self.settings.look != theme::LUNOX {
            return;
        }
        if let Some(mut all) = self.shared.wie_alle() {
            if relief::schalter(ui, &mut all, "Wie alle Lunox-Programme").changed() {
                self.shared.wie_alle_setzen(all);
                apply_look(ui.ctx(), &self.settings, &self.shared);
            }
        }
        let l = shared_look(&self.settings, &self.shared);
        let mut polar = l.map_or(self.settings.polar, |l| l.stil == "polar");
        if relief::schalter(ui, &mut polar, "Polarlicht").changed() {
            self.change_look(ui.ctx(), |s| (s.polar, s.fertig) = (polar, String::new()), |l| {
                let n = theme::fertig_nr(l.fertig);
                if theme::GRUNDTON[n] != 0.0 && l.farbton == theme::GRUNDTON[n] {
                    l.farbton = 0.0;
                }
                (l.stil, l.fertig) = (if polar { "polar" } else { "glas" }, "");
            });
        }
        if polar {
            // Die zehn Looks in Zeilen, die auch ins schmale Fenster passen
            let jetzt = theme::fertig_nr(shared_look(&self.settings, &self.shared).map_or(self.settings.fertig.as_str(), |l| l.fertig)).max(1);
            let zeilen: [(&str, usize, &[&str]); 3] = [
                ("looks-a", 1, &["Polarlicht", "Lunox", "Morgen", "Nacht"]),
                ("looks-b", 5, &["Himmel", "Kupfer", "Schwarz"]),
                ("looks-c", 8, &["Nordlicht", "Cover", "Porzellan"]),
            ];
            for (salz, ab, namen) in zeilen {
                let hier = jetzt.checked_sub(ab).filter(|i| *i < namen.len());
                if let Some(i) = relief::umschalter(ui, salz, namen, hier) {
                    let (n, id) = (ab + i, theme::FERTIG[ab + i]);
                    self.change_look(ui.ctx(), |s| (s.polar, s.fertig) = (true, id.into()), |l| (l.stil, l.fertig, l.farbton) = ("polar", id, theme::GRUNDTON[n]));
                }
            }
            ui.set_max_width(280.0);
            match theme::FERTIG[jetzt] {
                "himmel" => _ = ui.weak("Sonne und Mond nach der Uhrzeit, immer klarer Himmel über der Mitte Deutschlands."),
                "cover" => _ = ui.weak("Files kennt das Titelbild der Musik nicht und zeigt deshalb ruhige Farben."),
                _ => {}
            }
            let jetzt = l.map_or(self.settings.jahreszeit.as_str(), |l| l.jahreszeit);
            let jetzt = jahreszeit::NAMEN.iter().position(|n| *n == jetzt).or(Some(0));
            let zeit = jetzt.unwrap_or(0);
            let oben = relief::umschalter(ui, "jahreszeit", &["Auto", "Winter", "Frühl."], Some(zeit).filter(|z| *z < 3));
            let unten = relief::umschalter(ui, "jahreszeit2", &["Sommer", "Herbst", "Aus"], zeit.checked_sub(3));
            if let Some(i) = oben.or(unten.map(|i| i + 3)) {
                let n = jahreszeit::NAMEN[i];
                self.change_look(ui.ctx(), |s| s.jahreszeit = n.into(), |l| l.jahreszeit = n);
            }
            if relief::schalter(ui, &mut self.settings.bewegt, "Jahreszeit bewegt sich").changed() {
                apply_look(ui.ctx(), &self.settings, &self.shared);
            }
        }
        ui.add_space(4.0);
        // zugeklappt: Sonst füllt das Menü fast die ganze Fensterhöhe
        if ui.button("Knöpfe anpassen …").clicked() {
            ui.data_mut(|d| d.insert_temp(regler_seite(), true));
        }
    }

    /// Die vier Regler füllen das Menü allein: Neben oder unter dem Rest passen sie nicht ins kleine Fenster.
    fn regler_ui(&mut self, ui: &mut egui::Ui) {
        // sonst behält die Tafel die Breite des Menüs: dessen Knöpfe füllen die ganze Breite
        ui.set_max_width(290.0);
        ui.label(egui::RichText::new("Knöpfe anpassen (Doppelklick: normal)").size(12.0).weak());
        let mut w = shared_look(&self.settings, &self.shared).map_or_else(|| own_relief(&self.settings), |l| l.relief);
        let before = w;
        let n = relief::Werte::NORMAL;
        relief::regler(ui, "Tiefe", &mut w.tiefe, n.tiefe);
        relief::regler(ui, "Glanz", &mut w.glanz, n.glanz);
        relief::regler(ui, "Licht", &mut w.licht, n.licht);
        relief::regler(ui, "Ecken", &mut w.ecken, n.ecken);
        if w != before {
            self.change_look(
                ui.ctx(),
                |s| (s.relief, s.relief_glanz, s.relief_licht, s.relief_ecken) = (w.tiefe, w.glanz, w.licht, w.ecken),
                |l| l.relief = w,
            );
        }
        ui.add_space(4.0);
        if ui.button("Zurück").clicked() {
            ui.data_mut(|d| d.remove::<bool>(regler_seite()));
        }
    }

    /// Schalter, die Lunox OS von außen umstellen darf. Unbekanntes und falsche Werte werden übergangen.
    fn take_wishes(&mut self, w: &gemeinsam::Felder) {
        for (id, slot) in [
            ("versteckte", &mut self.settings.show_hidden),
            ("vorschau", &mut self.settings.preview),
            ("kompakt", &mut self.settings.compact),
        ] {
            if let Some(v) = w.get(id).and_then(|v| v.as_bool()) {
                *slot = v;
            }
        }
    }

    /// Steckbrief für Lunox OS, nur vom Hauptfenster und nur bei Änderungen.
    fn write_card(&mut self) {
        let s = &self.settings;
        let now = [s.show_hidden, s.preview, s.compact];
        if !self.secondary && self.picker.is_none() && self.card != Some(now) {
            self.card = Some(now);
            look::steckbrief(&[
                ("versteckte", "Versteckte Dateien zeigen", now[0]),
                ("vorschau", "Vorschau", now[1]),
                ("kompakt", "Engere Zeilen", now[2]),
            ]);
        }
    }

    /// „Jetzt wechseln": alles sichern, die neue Fassung an den eigenen Platz legen und starten.
    /// Meldet sie sich nicht, kommt die alte zurück und es geht hier weiter.
    fn switch_version(&mut self, ctx: &egui::Context) {
        let Some(f) = self.update.lock().unwrap().clone() else { return };
        if self.handover.is_some() {
            return;
        }
        if tray::secondary_running() {
            return self.tab().flash("Bitte zuerst die zusätzlichen Fenster schließen.");
        }
        if shellui::jobs_running() || !self.color_moves.is_empty() || shellhost::busy() {
            return self.tab().flash("Es wird noch etwas kopiert oder verschoben. Danach geht der Wechsel.");
        }
        self.shared.sichern();
        self.save_settings(true);
        let (tx, rx) = std::sync::mpsc::channel();
        self.handover = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(fassung::wechseln(&f, look::KENNUNG, &[]));
            ctx.request_repaint();
        });
    }

    /// Höchstens einmal am Tag nach der neuesten Marke fragen, die Antwort merken.
    fn neu_frame(&mut self, ctx: &egui::Context) {
        if let Some(m) = self.neu_antwort.lock().unwrap().take() {
            self.settings.neu_marke = m;
        }
        if !self.neu_moeglich || !self.settings.neu_fragen {
            return;
        }
        let jetzt = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if !neu::faellig(self.settings.neu_gefragt, jetzt) {
            return;
        }
        self.settings.neu_gefragt = jetzt;
        self.save_settings(true);
        let (antwort, ctx) = (self.neu_antwort.clone(), ctx.clone());
        std::thread::spawn(move || {
            if let Some(m) = neu::fragen() {
                *antwort.lock().unwrap() = Some(m);
                ctx.request_repaint();
            }
        });
    }

    /// Eine schon bekannte neuere Version, mit dem Knopf zur Download-Seite.
    fn neu_hinweis(&self, ui: &mut egui::Ui) {
        let Some(m) = neu::marke(&self.settings.neu_marke).filter(|m| *m > fassung::eigene() && self.neu_moeglich) else { return };
        let wann = fassung::wann(m);
        ui.add_space(4.0);
        ui.label(format!("Neue Version vom {} da", wann.split(',').next().unwrap_or_default()));
        if relief::knopf(ui, "Zur Download-Seite", true).clicked() {
            sys::open_path(std::path::Path::new(neu::SEITE));
        }
        ui.add_space(4.0);
    }

    /// Einmal pro Bild: Übergabe abschließen, nach einem Wechsel melden und aufräumen.
    fn version_frame(&mut self, ctx: &egui::Context) {
        if let Some(r) = self.handover.as_ref().and_then(|h| h.try_recv().ok()) {
            match r {
                Ok(()) => {
                    // Einstellungen sind gesichert und gehören jetzt der neuen Fassung
                    tray::remove_icon();
                    std::process::exit(0);
                }
                Err(e) => {
                    self.handover = None;
                    self.tab().flash(e);
                }
            }
        }
        grafik::bild();
        self.frames = self.frames.saturating_add(1);
        let Some(pid) = self.after else { return };
        if self.frames < 3 {
            return ctx.request_repaint();
        }
        if self.frames == 3 {
            fassung::bereit(look::KENNUNG);
        }
        if !fassung::zu_ende(pid) {
            return ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.after = None;
        fassung::aufraeumen();
        let r = tray::set_win_e(self.settings.win_e).and_then(|_| picker::listen(self.settings.file_dialogs, system::folders_active()));
        self.tab().flash(r.err().unwrap_or_else(|| "Neue Version läuft.".into()));
    }

    fn save_settings(&mut self, force: bool) {
        if self.handover.is_some() {
            return;
        }
        if self.secondary {
            return;
        }
        let s = &mut self.settings;
        s.panes = self.panes.iter().map(|p| p.tabs.iter().map(|t| t.state()).collect()).collect();
        s.active_tabs = self.panes.iter().map(|p| p.active).collect();
        s.split = self.panes.len() > 1;
        // Eine nur für diesen Bildschirm verkleinerte Größe ersetzt die gemerkte nicht
        if let Some(r) = self.window_rect.filter(|r| titlebar::merken([r.width() * self.punkt, r.height() * self.punkt], self.eingepasst)) {
            s.window_size = [r.width(), r.height()];
        }
        let json = serde_json::to_string(&self.settings).unwrap_or_default();
        if force || json != self.saved_json {
            match self.settings.save() {
                Ok(()) => self.saved_json = json,
                Err(e) => self.tab().flash(format!("Einstellungen nicht gespeichert: {e}")),
            }
        }
        self.last_save = Instant::now();
    }

    /// Auftrag von einem weiteren Start: Ordner (auch `::{…}`, `shell:…`) in neuem Tab, oder Suche.
    fn run_cmd(&mut self, c: tray::Cmd) {
        match c {
            tray::Cmd::Settings => self.open_sys_panel(),
            tray::Cmd::Reveal(raw) => {
                let path = PathBuf::from(raw);
                if let Some(dir) = path.parent() {
                    if self.tab().path() != dir {
                        self.new_tab(self.active_pane, dir.to_path_buf());
                    }
                    self.tab().filter.clear();
                    self.tab().set_filter();
                    self.search.mark_after_load(self.active_pane, &path);
                }
            }
            tray::Cmd::Open(raw) => {
                let raw = places::sauber(&raw);
                let p = places::resolve_typed(&raw).unwrap_or_else(|| PathBuf::from(&raw));
                let ap = self.active_pane;
                if p.is_dir() || places::is_virtual(&p) {
                    if self.tab().path() != p {
                        self.new_tab(ap, p);
                    }
                } else if let Some(d) = p.parent().filter(|_| p.exists()) {
                    self.new_tab(ap, d.to_path_buf());
                } else {
                    self.tab().flash(format!("Nicht gefunden: {raw}"));
                }
            }
            tray::Cmd::Search(q) => {
                self.active_pane = 0;
                self.search.start_with(q);
            }
        }
    }

    fn open_sys_panel(&mut self) {
        if self.secondary {
            if !tray::send("settings") {
                self.tab().flash(concat!("Bitte die Einstellungen im ", flink_core::app_name!(), "-Hauptfenster öffnen."));
            }
            return;
        }
        let t = system::Target::user();
        let exe = t.as_ref().and_then(system::switch_exe);
        let on = |sw| match (&t, &exe) {
            (Some(t), Some(e)) => system::is_on(t, sw, e),
            _ => false,
        };
        self.sys_panel = Some(SysPanel {
            autostart: system::autostart_on(),
            folders: on(system::Switch::Folders),
            msg: None,
        });
    }

    /// Einstellungsfenster: Hintergrund, Autostart, Standard für Ordner, Win+E.
    fn sys_panel_ui(&mut self, ctx: &egui::Context) {
        let Some(mut sp) = self.sys_panel.take() else { return };
        let mut open = true;
        let target = system::Target::user();
        let exe = target.as_ref().and_then(system::switch_exe);
        let installed = system::running_installed();
        egui::Window::new("Einstellungen")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.strong("Hintergrund");
                if relief::schalter(ui, &mut self.settings.tray, "Nach dem Schließen im Infobereich weiterlaufen").changed() {
                    tray::set_tray_mode(self.settings.tray);
                }
                ui.label(egui::RichText::new(concat!("Dann öffnet sich ", flink_core::app_name!(), " danach sofort. Beenden über das Symbol unten rechts.")).weak().small());
                ui.add_enabled_ui(installed, |ui| {
                    if relief::schalter(ui, &mut sp.autostart, "Mit Windows starten (im Hintergrund)").changed() {
                        let r = std::env::current_exe().map_err(|e| e.to_string()).and_then(|e| system::set_autostart(sp.autostart, &e));
                        if let Err(e) = r {
                            sp.msg = Some(e);
                        }
                        sp.autostart = system::autostart_on();
                    }
                });
                if self.neu_moeglich {
                    relief::schalter(ui, &mut self.settings.neu_fragen, "Von selbst nach neuen Versionen sehen");
                    self.neu_hinweis(ui);
                }
                ui.add_space(4.0);
                ui.strong("Explorer ersetzen");
                ui.add_enabled_ui(exe.is_some(), |ui| {
                    let set = |on: &mut bool, sw, sp_msg: &mut Option<String>| {
                        if let (Some(t), Some(e)) = (&target, &exe) {
                            if let Err(err) = system::set(t, sw, *on, e) {
                                *sp_msg = Some(err);
                            }
                            *on = system::is_on(t, sw, e);
                        }
                    };
                    if relief::schalter(ui, &mut sp.folders, concat!(flink_core::app_name!(), " als Standard für Ordner")).changed() {
                        set(&mut sp.folders, system::Switch::Folders, &mut sp.msg);
                        if let Err(e) = picker::listen(self.settings.file_dialogs, sp.folders) {
                            sp.msg = Some(e);
                        }
                    }
                    ui.label(
                        egui::RichText::new(
                            "Ordner vom Desktop, aus dem Startmenü und aus anderen Programmen öffnen sich dann hier. \
                             Ausschalten stellt den alten Zustand genau wieder her. Notfall: Lunox Files mit --zuruecksetzen starten (Anleitung liegt bei)",
                        )
                        .weak()
                        .small(),
                    );
                });
                if relief::schalter(ui, &mut self.settings.win_e, concat!("Win+E öffnet ", flink_core::app_name!(), )).changed() {
                    if let Err(e) = tray::set_win_e(self.settings.win_e) {
                        self.settings.win_e = !self.settings.win_e;
                        sp.msg = Some(e);
                    }
                    self.save_settings(true);
                }
                if relief::schalter(ui, &mut self.settings.file_dialogs, concat!(flink_core::app_name!(), " für die Dateiauswahl verwenden")).changed() {
                    if let Err(e) = picker::listen(self.settings.file_dialogs, sp.folders) {
                        self.settings.file_dialogs = !self.settings.file_dialogs;
                        sp.msg = Some(e);
                    }
                    self.save_settings(true);
                }
                ui.label(egui::RichText::new(concat!("Gilt, solange ", flink_core::app_name!(), " im Hintergrund läuft (Autostart an lassen).")).weak().small());
                ui.add_space(4.0);
                let where_ = if installed {
                    "installiert".to_string()
                } else if target.as_ref().is_some_and(|t| t.is_test()) {
                    "Testschlüssel aktiv".to_string()
                } else {
                    "nicht installiert: Autostart und Explorer-Schalter gehen nur in der installierten Version".to_string()
                };
                ui.label(egui::RichText::new(format!("{} vom {} · {where_}", flink_core::name::APP, fassung::wann(fassung::eigene()))).weak().small());
                if relief::knopf(ui, "Einführung zeigen", false).clicked() {
                    self.settings.einfuehrung = true;
                }
                ui.collapsing("Lizenzen", |ui| {
                    ui.label(egui::RichText::new("Lunox Files: © Lutrix09, Weitergeben nicht erlaubt").small());
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        ui.label(egui::RichText::new("Stil der Knöpfe nach „bti4-neu“:").small());
                        ui.label(egui::RichText::new(include_str!("../res/lizenzen/bti4-neu.txt")).weak().small());
                        ui.label(egui::RichText::new("Schrift Geist:").small());
                        ui.label(egui::RichText::new(include_str!("../res/schrift/Geist-LICENSE.txt")).weak().small());
                    });
                    // Lang: nur die sichtbaren Zeilen setzen
                    ui.label(egui::RichText::new("Pakete anderer:").small());
                    let zeilen: Vec<&str> = include_str!("../res/lizenzen/pakete.txt").lines().collect();
                    let hoch = ui.text_style_height(&egui::TextStyle::Small);
                    egui::ScrollArea::both().id_salt("pakete").max_height(180.0).show_rows(ui, hoch, zeilen.len(), |ui, sichtbar| {
                        for z in &zeilen[sichtbar] {
                            ui.add(egui::Label::new(egui::RichText::new(*z).weak().small()).extend());
                        }
                    });
                });
                if let Some(m) = &sp.msg {
                    ui.colored_label(theme::danger(), m);
                }
            });
        if open {
            self.sys_panel = Some(sp);
        }
    }

    pub fn new_tab(&mut self, pane: usize, path: PathBuf) {
        let sort = self.panes[pane].tabs[self.panes[pane].active].base_sort();
        let t = Tab::open(path, sort, &mut self.cache, self.waker.clone());
        let p = &mut self.panes[pane];
        p.tabs.insert(p.active + 1, t);
        p.active += 1;
    }

    pub fn close_tab(&mut self, pane: usize, idx: usize) {
        let p = &mut self.panes[pane];
        if p.tabs.len() > 1 {
            self.closed.push(p.tabs.remove(idx).state());
            if self.closed.len() > 20 { self.closed.remove(0); }
            if p.active >= p.tabs.len() || idx < p.active {
                p.active = p.active.saturating_sub(1).min(p.tabs.len() - 1);
            }
        }
    }

    fn restore_tab(&mut self) {
        let Some(state) = self.closed.pop() else {
            self.tab().flash("Kein geschlossener Tab in diesem Fenster");
            return;
        };
        if let Some(tab) = Tab::from_state(&state, &mut self.cache, self.waker.clone()) {
            let p = &mut self.panes[self.active_pane];
            p.active += 1;
            p.tabs.insert(p.active, tab);
            self.search.panes[self.active_pane].on = false;
        } else {
            self.tab().flash("Ordner nicht mehr verfügbar");
        }
    }

    pub fn change_pin(&mut self, path: &std::path::Path, add: bool) {
        match self.settings.edit_pin(path, add) {
            Ok(()) => self.tab().flash(if add { "Im Schnellzugriff angeheftet" } else { "Aus Schnellzugriff entfernt" }),
            Err(e) => self.tab().flash(e),
        }
    }

    fn visit(&mut self, path: PathBuf) {
        self.search.panes[self.active_pane].on = false;
        let pane = &mut self.panes[self.active_pane];
        pane.tabs[pane.active].go(path, &mut self.cache, true);
    }

    pub fn toggle_split(&mut self) {
        if self.panes.len() > 1 {
            // Strg+Umschalt+T holt sie zurück
            self.closed.extend(self.panes[1].tabs.iter().map(|t| t.state()));
            self.closed.drain(..self.closed.len().saturating_sub(20));
            self.panes.truncate(1);
            self.active_pane = 0;
            self.jobs_nach_links();
        } else {
            let (path, sort) = {
                let t = self.tab();
                (t.path().to_path_buf(), t.base_sort())
            };
            let t = Tab::open(path, sort, &mut self.cache, self.waker.clone());
            self.panes.push(Pane { tabs: vec![t], active: 0 });
            self.active_pane = 1;
        }
    }

    fn pane_ui(&mut self, ui: &mut egui::Ui, p: usize, ctx: &egui::Context) {
        let mut tab_acts = Vec::new();
        let mut tool_acts = Vec::new();
        let mut list_acts = Vec::new();
        let mut virt_acts = Vec::new();
        let mut filter_enter = false;
        let mut bar_act = None;
        let mut abbrechen = false;
        {
            let App { panes, settings, focus_filter, active_pane, icons, sizes, search, job_progress, git, cut_set, colors, color_pick, new_watch, .. } = self;
            let show_hidden = settings.show_hidden;
            let panes_len = panes.len();
            let preview_on = settings.preview;
            let pane = &mut panes[p];
            let titles: Vec<String> = pane.tabs.iter().map(|t| t.title()).collect();
            let progress = job_progress[p];
            let active = pane.active;
            let is_active_pane = *active_pane == p;
            // Tabs ganz oben in der Fensterleiste; die rechte Spalte lässt Platz für die Fensterknöpfe
            let outer = ui.max_rect().expand(8.0);
            let band = egui::Rect::from_min_size(outer.min, egui::vec2(outer.width(), titlebar::BAR_H));
            let rightmost = p + 1 == panes_len && !preview_on;
            let reserve = if rightmost { titlebar::BUTTONS_W } else { 0.0 };
            egui::Panel::top(("tabs", p)).show_separator_line(false).frame(egui::Frame::NONE).exact_size(titlebar::BAR_H - 8.0).show(ui, |ui| {
                // Die Leiste zeichnet bis an den Fensterrand und der Schatten der Reiter (16 Punkte) läuft aus, sonst sind sie abgeschnitten
                ui.set_clip_rect(band.expand(16.0));
                chrome::tab_bar(ui, &titles, active, band, reserve, progress, &mut tab_acts);
            });
            let tab = &mut pane.tabs[active];
            tab.folder.poll();
            tab.refresh_view(show_hidden);
            // Über das Windows-Menü „Neu“ Angelegtes: markieren und gleich umbenennen
            if let Some((dir, before, since)) = new_watch.as_ref() {
                if since.elapsed() > Duration::from_secs(8) {
                    *new_watch = None;
                } else if tab.path() == dir.as_path() {
                    let l = tab.folder.listing();
                    let fresh = tab.view(show_hidden).iter().map(|&i| l.name(i)).find(|n| !before.contains(*n)).map(str::to_string);
                    if let Some(name) = fresh {
                        tab.sel.clear();
                        tab.sel.insert(name.clone());
                        tab.anchor = Some(name.clone());
                        tab.focus = Some(name.clone());
                        tab.pending_rename = Some(name);
                        *new_watch = None;
                    } else {
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                    }
                }
            }
            if let Some(name) = tab.pending_rename.clone() {
                if let Some(pos) = tab.pos_of(&name, show_hidden) {
                    tab.pending_rename = None;
                    tab.rename = Some(Rename { orig: name.clone(), text: name, first: true });
                    tab.ensure_visible(pos, false);
                }
            }
            // Look „Glut": Werkzeugleiste, Liste und Statuszeile liegen in einer Karte
            let mut card_ui;
            let mut foot = None;
            let ui: &mut egui::Ui = if theme::geraet() {
                let r = ui.available_rect_before_wrap();
                theme::tile(ui.painter(), r, 16);
                card_ui = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(6.0, 5.0))));
                &mut card_ui
            } else if grund::an() {
                // Glastafel, die Statuszeile steht darunter frei auf dem Hintergrund
                let mut r = outer.with_min_y(band.bottom() + 2.0).shrink2(egui::vec2(grund::SPALT, 0.0));
                r.max.y = outer.bottom() - grund::FUSS;
                if p == 1 {
                    r.min.x -= grund::SPALT;
                }
                grund::tafel(ui.painter(), r, panes_len > 1 && is_active_pane);
                foot = Some(egui::Rect::from_min_max(egui::pos2(r.left() + 12.0, r.bottom()), egui::pos2(r.right() - 12.0, outer.bottom())));
                card_ui = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(12.0, 10.0))));
                &mut card_ui
            } else {
                &mut *ui
            };
            egui::Panel::top(("tools", p)).show_separator_line(false).show(ui, |ui| {
                ui.add_space(2.0);
                let mut ff = *focus_filter && is_active_pane;
                let wanted = ff;
                chrome::toolbar(ui, p, tab, &mut settings.view, &mut ff, &mut tool_acts);
                if wanted && !ff {
                    *focus_filter = false;
                }
                let fid = egui::Id::NULL.with(("filter", p));
                if ui.memory(|m| m.had_focus_last_frame(fid)) && !ui.memory(|m| m.has_focus(fid)) && ui.input(|i| i.key_pressed(Key::Enter)) {
                    filter_enter = true;
                }
                ui.add_space(2.0);
            });
            search.bar(ui, p, tab, show_hidden);
            tab.refresh_view(show_hidden);
            // Git-Projekt? Dann Markierungen für geänderte Dateien
            let marks = if tab.virt.is_none() && tray::main_visible() { git.marks(tab.path(), tab.folder.revision(), &settings.git_ja) } else { None };
            if let Some(r) = foot {
                let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(("status", p)).max_rect(r));
                ui.set_clip_rect(r);
                status_bar(&mut ui, tab, show_hidden, sizes, marks.as_ref(), &mut settings.git_ja, progress.is_some().then_some(&mut abbrechen));
            } else {
                egui::Panel::bottom(("status", p)).show_separator_line(true).show(ui, |ui| {
                    status_bar(ui, tab, show_hidden, sizes, marks.as_ref(), &mut settings.git_ja, progress.is_some().then_some(&mut abbrechen));
                });
            }
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                let mut cx = ListCtx { show_hidden, widths: &mut settings.col_widths, mode: settings.view, icons, sizes, git: marks.as_ref(), cut: cut_set, colors, picking: color_pick.is_some() || settings.einfuehrung };
                if search.active(p) {
                    search.results_ui(ui, p, cx.icons, colors);
                } else if let Some(v) = tab.virt.as_mut() {
                    places::list_ui(ui, v, cx.icons, is_active_pane, &mut virt_acts);
                } else {
                    view::list_ui(ui, tab, &mut cx, &mut list_acts);
                    bar_act = chrome::action_bar(ui, tab);
                }
            });
            if filter_enter && !search.active(p) && !tab.view(show_hidden).is_empty() {
                tab.move_focus(0, false, false, show_hidden);
            }
        }
        self.apply_list_acts(p, list_acts, ctx);
        if abbrechen {
            self.cancel_jobs(p);
        }
        if let Some(a) = bar_act {
            self.active_pane = p;
            match a {
                chrome::BarAct::Copy => self.do_copy(ctx, false),
                chrome::BarAct::Cut => self.do_copy(ctx, true),
                chrome::BarAct::Rename => self.start_rename(),
                chrome::BarAct::Delete => self.do_recycle(),
                chrome::BarAct::CopyPath => {
                    let paths = self.selected_or_focus();
                    ctx.copy_text(flink_shell::open::paths_as_text(&paths));
                    self.tab().flash("Pfad kopiert");
                }
                chrome::BarAct::Clear => self.tab().sel.clear(),
            }
        }
        self.apply_virtual_acts(p, virt_acts, ctx);
        self.apply_search_acts(ctx);
        for a in tab_acts {
            self.active_pane = p;
            match a {
                TabAct::Activate(i) => self.panes[p].active = i,
                TabAct::Close(i) => self.close_tab(p, i),
                TabAct::New => {
                    let path = self.panes[p].tabs[self.panes[p].active].path().to_path_buf();
                    self.new_tab(p, path);
                }
            }
        }
        for a in tool_acts {
            self.active_pane = p;
            match a {
                ToolAct::Back => {
                    let c = &mut self.cache;
                    let pane = &mut self.panes[p];
                    pane.tabs[pane.active].go_back(c);
                }
                ToolAct::Forward => {
                    let c = &mut self.cache;
                    let pane = &mut self.panes[p];
                    pane.tabs[pane.active].go_forward(c);
                }
                ToolAct::Up => {
                    let c = &mut self.cache;
                    let pane = &mut self.panes[p];
                    pane.tabs[pane.active].go_up(c);
                }
                ToolAct::Reload => {
                    let path = self.tab().path().to_path_buf();
                    self.git.forget(&path);
                    self.tab().reload();
                }
                ToolAct::GoPath(s) => self.go_path(s),
                ToolAct::SetMode(m) => {
                    self.settings.view = m;
                    if let Some(picker) = &mut self.picker {
                        picker.save_view(m);
                    }
                }
            }
        }
    }
}

fn status_bar(ui: &mut egui::Ui, tab: &mut Tab, show_hidden: bool, sizes: &dirsize::DirSizes, git: Option<&gitstat::DirMarks>, git_ja: &mut Vec<String>, abbrechen: Option<&mut bool>) {
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if grund::an() {
            // Lämpchen wie in Lunox OS: grün, sobald alles da ist
            let col = match tab.folder.status() {
                _ if tab.virt.as_ref().is_some_and(|v| v.is_loading()) => accent(),
                _ if tab.virt.is_some() => theme::GRUEN,
                Status::Ready => theme::GRUEN,
                Status::Loading | Status::Refreshing => accent(),
                Status::TimedOut | Status::Failed(_) => theme::danger(),
            };
            let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 18.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 5.5, col.gamma_multiply(0.22));
            ui.painter().circle_filled(r.center(), 3.0, col);
        }
        if let Some(v) = &tab.virt {
            ui.label(format!("{} Elemente", v.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((m, at)) = &tab.message {
                    if at.elapsed() < Duration::from_secs(5) {
                        ui.label(egui::RichText::new(m).color(crate::theme::accent_text()));
                        ui.ctx().request_repaint_after(Duration::from_millis(500));
                    }
                }
                if v.is_loading() {
                    ui.label(egui::RichText::new("lädt …").weak());
                }
            });
            return;
        }
        let n = tab.view(show_hidden).len();
        let total = tab.folder.total();
        let mut left = format!("{n} Elemente");
        if !tab.filter.is_empty() {
            left.push_str(&format!(" (von {total})"));
        }
        ui.label(egui::RichText::new(left).size(12.5).color(theme::num_color(theme::pal().weak)));
        if let Some(root) = git.and_then(|g| g.frage.as_ref()) {
            if ui.small_button("Git-Status zeigen").on_hover_text("Nur für Ordner, denen du vertraust: Git kann dabei Programme starten, die in diesem Projekt eingetragen sind.").clicked() {
                git_ja.push(root.to_string_lossy().into_owned());
            }
        } else if let Some(g) = git {
            let text = match g.total {
                0 => format!("{}  ·  sauber", g.branch),
                1 => format!("{}  ·  1 Änderung", g.branch),
                n => format!("{}  ·  {n} Änderungen", g.branch),
            };
            theme::chip(ui, &text, Some(theme::Glyph::Branch), theme::pal().weak).on_hover_text("Git-Projekt: Zweig und geänderte Dateien in diesem Ordner");
        }
        if !tab.sel.is_empty() {
            // Ordner zählen mit, sobald ihre Größe bekannt ist; fehlt noch eine, steht "…" dahinter.
            let rev = tab.folder.revision().wrapping_mul(1_000_003).wrapping_add(sizes.revision());
            let (r, selection_rev, size) = tab.size_cache;
            let size = if r == rev && selection_rev == tab.sel.revision {
                size
            } else {
                let l = tab.folder.listing();
                let mut sum = 0u64;
                let mut open = false;
                let mut dirs = Vec::new();
                for &i in tab.view(show_hidden) {
                    let e = l.entry(i);
                    if tab.sel.contains(l.name(i)) {
                        if e.is_dir() {
                            dirs.push(tab.path().join(l.name(i)));
                        } else {
                            sum += e.size;
                        }
                    }
                }
                for i in sizes.get_many(dirs.iter().map(|p| p.as_path())) {
                    match i {
                        Some(i) => {
                            sum += i.bytes;
                            open |= !i.done;
                        }
                        None => open = true,
                    }
                }
                // oberstes Bit = noch unvollständig
                let packed = sum | if open { 1 << 63 } else { 0 };
                tab.size_cache = (rev, tab.sel.revision, packed);
                packed
            };
            let more = if size >> 63 == 1 { " …" } else { "" };
            theme::chip(ui, &format!("{} ausgewählt  ·  {}{more}", tab.sel.len(), view::fmt_bytes_long(size & !(1 << 63))), Some(theme::Glyph::Check), theme::accent_text());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(a) = abbrechen {
                *a |= ui.small_button("Abbrechen").clicked();
            }
            if let Some((m, at)) = &tab.message {
                if at.elapsed() < Duration::from_secs(5) {
                    ui.label(egui::RichText::new(m).color(crate::theme::accent_text()));
                    ui.ctx().request_repaint_after(Duration::from_millis(500));
                }
            }
            match tab.folder.status() {
                Status::Loading => {
                    ui.label(egui::RichText::new("lädt …").weak());
                }
                Status::Refreshing => {
                    ui.label(egui::RichText::new("aktualisiert …").weak());
                }
                Status::TimedOut => {
                    ui.label(egui::RichText::new("keine Antwort (Netzlaufwerk?)").color(egui::Color32::from_rgb(235, 150, 60)));
                }
                Status::Failed(_) => {
                    ui.label(egui::RichText::new("Fehler beim Lesen").color(theme::danger()));
                }
                Status::Ready => {
                    if let Some(t) = tab.folder.load_time() {
                        theme::chip(ui, &format!("{} ms", t.as_millis()), Some(theme::Glyph::Bolt), theme::accent_text())
                            .on_hover_text("So lange hat das Lesen dieses Ordners gedauert");
                    }
                }
            }
        });
    });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if picker::STANDBY.load(std::sync::atomic::Ordering::Acquire) {
            ui.centered_and_justified(|ui| ui.heading(flink_core::name::APP));
            return;
        }
        let ctx = ui.ctx().clone();
        self.version_frame(&ctx);
        self.neu_frame(&ctx);
        self.punkt = ctx.pixels_per_point();
        self.paste_key = shellhost::take_paste_key();
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F11)) {
            titlebar::vollbild(&ctx, !titlebar::ist_vollbild());
        }
        // Im Vollbild bleibt die gemerkte Fenstergröße stehen
        let maximized = if titlebar::ist_vollbild() { self.settings.maximized } else { ctx.input(|i| i.viewport().maximized.unwrap_or(false)) };
        if !maximized && !titlebar::ist_vollbild() {
            if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
                self.window_rect = Some(r);
            }
            if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                self.settings.window_pos = Some([r.min.x, r.min.y]);
            }
        }
        self.settings.maximized = maximized;

        // aktive Hälfte per Klick
        if self.panes.len() > 1 && ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                if self.pane_rects[0].contains(pos) {
                    self.active_pane = 0;
                } else if self.pane_rects[1].contains(pos) {
                    self.active_pane = 1;
                }
            }
        }
        view::set_compact(self.settings.compact);
        if theme::look() != self.settings.look.min(theme::LOOKS.len() as u8 - 1) {
            theme::set_look(self.settings.look);
            apply_look(&ctx, &self.settings, &self.shared);
        }
        if self.shared.bild(&ctx) {
            apply_look(&ctx, &self.settings, &self.shared);
        }
        if grund::wartet() {
            apply_look(&ctx, &self.settings, &self.shared);
        }
        // Der Himmel stellt sich alle zehn Minuten nach, aber nur, solange das Fenster zeichnet
        let (_, stempel) = theme::fertig_stand();
        if theme::neu().is_some() && stempel != 0 {
            if stempel != (sys::unix() / 600) as u32 {
                apply_look(&ctx, &self.settings, &self.shared);
            }
            ctx.request_repaint_after(Duration::from_secs(600));
        }
        self.polar_einmal(&ctx);
        if theme::geraet() {
            theme::backdrop(&ctx);
        }
        // Versteckt im Infobereich braucht niemand die Bilder
        if grund::an() {
            grund::malen(&ctx, self.secondary || self.picker.is_some() || tray::main_visible());
        }
        // Oberflächengröße: Menü setzt settings.ui_scale, Strg+Plus/Minus ändert egui direkt (dann übernehmen)
        let groesse = gemeinsame_groesse(&self.settings, &self.shared);
        let soll = (self.settings.ui_scale.clamp(0.6, 1.6) * groesse).clamp(0.5, 2.0);
        if (self.scale_applied - soll).abs() > 0.001 {
            ctx.set_zoom_factor(soll);
            self.scale_applied = ctx.zoom_factor();
        } else if (ctx.zoom_factor() - self.scale_applied).abs() > 0.001 {
            self.scale_applied = ctx.zoom_factor();
            self.settings.ui_scale = self.scale_applied / groesse;
        }
        titlebar::begin_frame(ctx.pixels_per_point());
        // eframe malt auch bei verstecktem Fenster weiter: dann keine Suche anwerfen
        self.search.paused = !tray::main_visible();
        if tray::main_visible() && self.last_pins.elapsed() > Duration::from_millis(700) {
            let _ = self.settings.refresh_pins();
            self.last_pins = Instant::now();
        }
        self.shell_frame(&ctx);
        self.track_cut();
        // Strg+Umschalt+N zuerst: Strg+N würde es sonst mitverschlucken
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::N)) {
            self.new_folder();
        }
        if let Some((paths, at)) = self.color_pick.clone() {
            if let Some(choice) = foldercolor::picker(&ctx, at) {
                if let Some(c) = choice {
                    self.colors.set(&paths, c);
                }
                self.color_pick = None;
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::N)) {
            if !tray::new_window(Some(self.tab().path())) {
                self.tab().flash("Neues Fenster konnte nicht geöffnet werden.");
            }
        }
        self.palette_ui(&ctx);
        if !self.palette.open && (self.picker.is_none() || !ctx.memory(|m| m.has_focus(picker::filename_id()))) {
            self.handle_keys(&ctx);
        }
        if self.picker.is_some() {
            self.picker_bar(ui, &ctx);
        }
        self.icons.begin_frame();
        self.order_dir_sizes();
        self.feed_dir_sizes_to_sort(&ctx);

        // Seitenleiste
        let cur = self.tab().path().to_path_buf();
        if self.recent.first() != Some(&cur) && !places::is_virtual(&cur) {
            self.recent.retain(|p| p != &cur);
            self.recent.insert(0, cur.clone());
            self.recent.truncate(12);
        }
        let pins = self.settings.pins.clone();
        let mut side_acts = Vec::new();
        let mut drives = self.drives.lock().unwrap().clone();
        {
            let order = &self.settings.drive_order;
            let rank = |root: &str| order.iter().position(|o| o.eq_ignore_ascii_case(root)).unwrap_or(usize::MAX);
            drives.sort_by(|a, b| rank(&a.root).cmp(&rank(&b.root)).then_with(|| a.root.cmp(&b.root)));
        }
        let places = self.places.clone();
        let sw = self.settings.sidebar_width;
        let (logo, logo_x) = (self.logo.clone(), self.logo_x.clone());
        let side_frame = if grund::an() {
            egui::Frame::new().inner_margin(egui::Margin { left: 20, right: 12, top: 8, bottom: 1 })
        } else {
            egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 8, top: 8, bottom: 8 }).fill(theme::pal().side)
        };
        let side = egui::Panel::left("seitenleiste").frame(side_frame).show_separator_line(false).resizable(true).default_size(sw).min_size(194.0).max_size(420.0).show(ui, |ui| {
            titlebar::sidebar_header(ui, &logo, &logo_x, ui.clip_rect().top());
            if grund::an() {
                let r = ui.max_rect();
                let r = egui::Rect::from_min_max(
                    egui::pos2(r.left() - 12.0, ui.clip_rect().top() + titlebar::BAR_H + 2.0),
                    // 3 Punkte Luft zu den Knöpfen darunter, sonst stoßen sie an die Tafel
                    egui::pos2(r.right() + 12.0, r.bottom() - 2.0 - grund::FUSS),
                );
                grund::tafel(ui.painter(), r, false);
                ui.add_space(8.0);
            }
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.add_space(2.0);
                // Zeile gleich so hoch wie die Knöpfe, sonst wächst sie nach unten aus dem Fenster
                let height = std::mem::replace(&mut ui.spacing_mut().interact_size.y, 30.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = height;
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let bs = egui::vec2(32.0, 30.0);
                    let r = theme::icon_button(ui, "einst", theme::Glyph::Gear, bs, true, self.sys_panel.is_some()).on_hover_text("Einstellungen");
                    if r.clicked() {
                        if self.sys_panel.is_some() {
                            self.sys_panel = None;
                        } else {
                            self.open_sys_panel();
                        }
                    }
                    let r = theme::icon_button(ui, "layout", theme::Glyph::Layout, bs, true, false).on_hover_text("Ansicht und Layout");
                    let menue = egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                        ui.set_min_width(260.0);
                        if ui.data(|d| d.get_temp::<bool>(regler_seite())).unwrap_or(false) {
                            self.regler_ui(ui);
                            return;
                        }
                        // Zwei Spalten: Untereinander passt es nicht ins kleine Fenster, und scrollen soll hier niemand
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                            let mut split = self.panes.len() > 1;
                            if relief::schalter(ui, &mut split, "Zwei Bereiche   F3").changed() {
                                self.toggle_split();
                            }
                            relief::schalter(ui, &mut self.settings.preview, "Vorschau   Alt+P");
                            relief::schalter(ui, &mut self.settings.show_hidden, "Versteckte Dateien");
                            relief::schalter(ui, &mut self.settings.compact, "Kompakt (engere Zeilen)");
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new("Aussehen (Lunox auch hell, die anderen nur dunkel)").size(12.0).weak());
                            if let Some(i) = relief::umschalter(ui, "looks", &theme::LOOKS, Some(self.settings.look as usize)) {
                                self.settings.look = i as u8;
                            }
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new("Größe der Oberfläche   Strg +/−").size(12.0).weak());
                            let stufen = [0.75f32, 0.85, 0.9, 1.0, 1.15];
                            let jetzt = stufen.iter().position(|v| (self.settings.ui_scale - v).abs() < 0.02);
                            if let Some(i) = relief::umschalter(ui, "groesse", &["75 %", "85 %", "90 %", "100 %", "115 %"], jetzt) {
                                self.settings.ui_scale = stufen[i];
                            }
                            ui.add_space(2.0);
                            let mut light = self.is_light();
                            if relief::schalter(ui, &mut light, "Helles Design").changed() {
                                self.set_light(ui.ctx(), light);
                            }
                            if theme::neu().is_none() || shared_look(&self.settings, &self.shared).is_some() {
                                ui.add_space(4.0);
                                ui.label(egui::RichText::new("Akzentfarbe").size(12.0).weak());
                                ui.horizontal(|ui| {
                                    for (i, (name, col)) in theme::ACCENTS.iter().enumerate() {
                                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
                                        let on = theme::accent() == *col;
                                        let p = ui.painter();
                                        p.circle_filled(rect.center(), 9.0, *col);
                                        if on || resp.hovered() {
                                            p.circle_stroke(rect.center(), 12.0, egui::Stroke::new(1.5, if on { *col } else { theme::pal().weak }));
                                        }
                                        if resp.on_hover_text(*name).clicked() {
                                            self.set_accent(ui.ctx(), i as u8);
                                        }
                                    }
                                });
                            }
                            });
                            ui.add_space(12.0);
                            ui.vertical(|ui| {
                                // enger: Mit offenen Reglern muss es auch ins kleinste Fenster passen
                                ui.spacing_mut().item_spacing.y = 2.0;
                                self.look_ui(ui);
                            });
                        });
                    });
                    // zu: beim nächsten Öffnen wieder das Menü, nicht die Regler
                    if menue.is_none() {
                        ui.data_mut(|d| d.remove::<bool>(regler_seite()));
                    }
                    let light = self.is_light();
                    let r = theme::icon_button(ui, "hell", if light { theme::Glyph::Moon } else { theme::Glyph::Sun }, bs, true, false)
                        .on_hover_text(if light { "Dunkles Design" } else { "Helles Design" });
                    if r.clicked() {
                        self.set_light(ui.ctx(), !light);
                    }
                    if !self.closed.is_empty() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::icon_button(ui, "wieder", theme::Glyph::Reload, bs, true, false).on_hover_text("Tab wieder öffnen (Strg+Umschalt+T)").clicked() {
                                self.restore_tab();
                            }
                        });
                    }
                });
                ui.spacing_mut().interact_size.y = height;
                ui.add_space(2.0);
                if grund::an() {
                    // Die Knöpfe stehen unter der Tafel, die Liste endet darin
                    ui.add_space(15.0);
                } else {
                    let y = ui.cursor().bottom();
                    let r = ui.max_rect();
                    ui.painter().hline(r.left()..=r.right(), y, egui::Stroke::new(1.0, theme::pal().line));
                    ui.add_space(4.0);
                }
                let new = self.update.lock().unwrap().as_ref().map(|f| f.bau);
                if let Some(bau) = new.filter(|_| self.picker.is_none()) {
                    ui.add_space(4.0);
                    let running = self.handover.is_some();
                    let text = if running { "Wechsle …" } else { "Neue Version starten" };
                    let r = ui.add_enabled_ui(!running, |ui| relief::knopf(ui, text, true)).inner;
                    if r.on_hover_text(format!("Vom {}. Deine Einstellungen bleiben, wie sie sind.", fassung::wann(bau))).clicked() {
                        self.switch_version(ui.ctx());
                    }
                    ui.add_space(4.0);
                }
                if self.settings.neu_fragen {
                    self.neu_hinweis(ui);
                }
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    chrome::sidebar(ui, &pins, &places, &drives, &cur, &self.recent, &self.colors, &mut side_acts);
                });
            });
        });
        self.settings.sidebar_width = side.response.rect.width();
        for a in side_acts {
            match a {
                SideAct::Go(p) => self.visit(p),
                SideAct::Pin(p, add) => self.change_pin(&p, add),
                SideAct::NewTab(p) => {
                    let ap = self.active_pane;
                    self.new_tab(ap, p);
                }
                SideAct::Menu(p, pinned, at) => self.open_side_menu(p, pinned, at),
                SideAct::MoveDrive(root, delta) => {
                    // aktuelle Reihenfolge festschreiben, dann verschieben
                    let mut order: Vec<String> = drives.iter().map(|d| d.root.clone()).collect();
                    if let Some(i) = order.iter().position(|r| *r == root) {
                        let j = (i as i32 + delta).clamp(0, order.len() as i32 - 1) as usize;
                        let item = order.remove(i);
                        order.insert(j, item);
                        self.settings.drive_order = order;
                    }
                }
            }
        }

        // Vorschaufenster
        if self.settings.preview {
            let target = self.preview_target();
            self.preview.set_target(target);
            let extra = self.preview_dir_size();
            let w = self.settings.preview_width;
            let glass = grund::an();
            let mut frame = egui::Frame::side_top_panel(ui.style());
            if glass {
                frame.inner_margin = egui::Margin { left: 16, right: 24, top: 2, bottom: grund::FUSS as i8 + 12 };
            }
            let r = egui::Panel::right("vorschau").frame(frame).show_separator_line(false).resizable(true).default_size(w).min_size(200.0).max_size(900.0).show(ui, |ui| {
                // obere Leiste mit Platz für die Fensterknöpfe
                let clip = ui.clip_rect();
                let band = egui::Rect::from_min_max(clip.min, egui::pos2(clip.right(), clip.top() + titlebar::BAR_H));
                titlebar::paint_bar(ui, band);
                titlebar::drag_area(egui::Rect::from_min_max(band.min, egui::pos2(band.right() - titlebar::BUTTONS_W, band.bottom())));
                ui.allocate_rect(egui::Rect::from_min_max(ui.max_rect().min, egui::pos2(ui.max_rect().right(), band.bottom() + 4.0)), egui::Sense::hover());
                let full = ui.clip_rect();
                if glass {
                    let r = egui::Rect::from_min_max(egui::pos2(clip.left(), band.bottom() + 2.0), egui::pos2(clip.right() - grund::SPALT, clip.bottom() - grund::FUSS));
                    grund::tafel(ui.painter(), r, false);
                    ui.add_space(6.0);
                    return self.preview.ui(ui, extra, "Datei auswählen für die Vorschau");
                }
                ui.painter().vline(full.left(), full.top() + titlebar::BAR_H..=full.bottom(), egui::Stroke::new(1.0, theme::pal().line));
                self.preview.ui(ui, extra, "Datei auswählen für die Vorschau");
            });
            self.settings.preview_width = r.response.rect.width();
        }

        // Hälften
        let pane_frame = egui::Frame::new().inner_margin(egui::Margin::same(8)).fill(ui.visuals().panel_fill);
        if self.panes.len() > 1 {
            let w = ui.available_width() / 2.0;
            let a = egui::Panel::left("pane_a").frame(pane_frame.clone()).show_separator_line(!grund::an()).resizable(true).default_size(w).min_size(if grund::an() { 340.0 } else { 260.0 }).show(ui, |ui| {
                self.pane_ui(ui, 0, &ctx);
            });
            self.pane_rects[0] = a.response.rect;
            let b = egui::CentralPanel::default().frame(pane_frame.clone()).show(ui, |ui| {
                self.pane_ui(ui, 1, &ctx);
            });
            self.pane_rects[1] = b.response.rect;
            if !grund::an() {
                let r = self.pane_rects[self.active_pane];
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(r.width(), 2.0)), 0, accent());
            }
        } else {
            self.active_pane = 0;
            egui::CentralPanel::default().frame(pane_frame.clone()).show(ui, |ui| {
                self.pane_ui(ui, 0, &ctx);
            });
        }

        self.intro_ui(&ctx);
        self.sys_panel_ui(&ctx);
        titlebar::window_buttons(&ctx, self.hwnd.map(|h| windows::Win32::Foundation::HWND(h as *mut _)));
        titlebar::end_frame();
        devshot::frame(&ctx);
        if let Some(q) = devshot::pending_palette() {
            self.open_palette_with(q);
        }
        if let Some(n) = devshot::pending_select() {
            let t = self.tab();
            t.sel.clear();
            t.sel.insert(n.clone());
            t.focus = Some(n.clone());
            t.anchor = Some(n);
        }
        self.icons.end_frame();
        shellhost::end_frame(ctx.pixels_per_point());
        let mut title = format!("{} – {}", self.tab().title(), flink_core::name::APP);
        if let Some(picker) = &self.picker {
            title = format!("{} · {title}", picker.title());
        }
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if !self.secondary && self.last_save.elapsed() > Duration::from_secs(10) {
            self.save_settings(false);
        }
    }

    /// Nach Ziehen aus Flink heraus verschluckt OLE das Loslassen der Maustaste: hier nachreichen.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        devshot::input(raw);
        // Damit löscht egui in Textfeldern Zeichen, Wort oder Zeilenrest. Unter Windows erwartet das niemand.
        if _ctx.text_edit_focused() {
            raw.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::H | egui::Key::K | egui::Key::U | egui::Key::W, modifiers, .. } if modifiers.ctrl));
        }
        if shellhost::take_release() {
            raw.events.push(egui::Event::PointerButton {
                pos: shellhost::cursor_points(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: shellhost::modifiers(),
            });
        }
    }

    /// Läuft auch bei verstecktem Fenster (Infobereich): Aufträge annehmen, beim Verstecken speichern.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if picker::STANDBY.load(std::sync::atomic::Ordering::Acquire) {
            picker::activate(self, _ctx);
        }
        for c in tray::take_inbox() {
            self.run_cmd(c);
        }
        // Versteckt oder minimiert zeichnet niemand: Aufträge hier zu Ende führen, dann das vorgemerkte Beenden nachholen
        let finger = _ctx.input(|i| i.any_touches());
        _ctx.options_mut(|o| o.input_options.max_click_duration = if finger { 0.8 } else { f64::INFINITY });
        self.poll_jobs(_ctx);
        if !shellui::jobs_running() && tray::BEENDEN_OFFEN.swap(false, std::sync::atomic::Ordering::Relaxed) {
            if tray::fenster_weg() {
                // Beim Verstecken wurde vor dem Ende der Aufträge gespeichert, etwa ohne die mitgezogenen Ordnerfarben
                self.shared.sichern();
                self.save_settings(true);
                tray::quit();
            }
        }
        // Lunox OS soll das Programm auch kennen und einstellen können, wenn nur das Symbol läuft
        if let Some(w) = look::wuensche() {
            self.take_wishes(&w);
            self.save_settings(true);
            look::wuensche_erledigt(w);
        }
        self.write_card();
        if tray::HIDDEN_NOW.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.save_settings(true);
        }
        // im Hintergrund klein und still bleiben: Suchindex freigeben
        if !tray::main_visible() {
            self.search.release();
            if self.sizes_key != 0 {
                self.sizes.pause();
                self.sizes_key = 0;
            }
        }
    }

    fn on_exit(&mut self) {
        tray::remove_icon();
        self.shared.sichern();
        self.save_settings(true);
    }
}

/// Was beim Start auf der Befehlszeile stand.
struct Args {
    tray: bool,
    secondary: bool,
    cmd: Option<tray::Cmd>,
}

fn parse_args() -> Args {
    let mut tray_start = false;
    let mut secondary = false;
    let mut cmd = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--tray" => tray_start = true,
            "--fenster" => secondary = true,
            "--nach" => {
                it.next();
            }
            "--suche" => cmd = it.next().map(tray::Cmd::Search),
            _ if a.starts_with("--") => {}
            _ if cmd.is_none() => cmd = Some(tray::Cmd::Open(places::sauber(&a))),
            _ => {}
        }
    }
    Args { tray: tray_start && !secondary, secondary, cmd }
}

/// Absturz (Rust-Panik) in `%APPDATA%\flink\absturz.log` festhalten, sonst verschwindet das Fenster spurlos.
fn install_panic_log() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(dir) = std::env::var_os("APPDATA") {
            let dir = std::path::Path::new(&dir).join(flink_core::name::DATA);
            let _ = std::fs::create_dir_all(&dir);
            let bt = std::backtrace::Backtrace::force_capture();
            let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let text = format!("--- Absturz (Unix-Zeit {when}), Version {}\n{info}\n{bt}\n", env!("CARGO_PKG_VERSION"));
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("absturz.log")) {
                let _ = f.write_all(text.as_bytes());
            }
        }
        prev(info);
    }));
}

fn main() -> eframe::Result {
    install_panic_log();
    // Paket 8: Installieren / Entfernen (still, ohne Fenster)
    match std::env::args().nth(1).as_deref() {
        Some("--admin-dateiauswahl") => {
            std::process::exit(if picker::admin_dialogs().is_ok() { 0 } else { 1 });
        }
        Some("--win-e-dienst") => {
            tray::hotkey_service();
            return Ok(());
        }
        Some("--install") => {
            unsafe {
                let _ = windows::Win32::System::Ole::OleInitialize(None);
            }
            let r = system::install();
            // aus der Einführung heraus: die installierte Fassung danach zeigen, oder sagen, woran es lag
            if std::env::args().nth(2).as_deref() == Some("zeigen") {
                match (&r, system::installed_exe()) {
                    (Ok(()), Some(exe)) => _ = std::process::Command::new(exe).spawn(),
                    (Err(e), _) => titlebar::meldung(&format!("Installieren ging nicht: {e}")),
                    _ => {}
                }
            }
            std::process::exit(if r.is_ok() { 0 } else { 1 });
        }
        Some("--uninstall") => std::process::exit(if system::uninstall().is_ok() { 0 } else { 1 }),
        Some("--einrichten") => std::process::exit(if system::integrate(true, false).is_ok() { 0 } else { 1 }),
        Some("--zuruecksetzen") => std::process::exit(if system::integrate(false, false).is_ok() { 0 } else { 1 }),
        // Schalter "Standard für Ordner" / "Win+E" ohne Oberfläche: flink.exe --standard an|aus [win-e]
        Some("--standard") => {
            let on = match std::env::args().nth(2).as_deref() {
                Some("an") => true,
                Some("aus") => false,
                _ => std::process::exit(2),
            };
            if std::env::args().nth(3).as_deref() == Some("win-e") {
                std::process::exit(if system::integrate(on, true).is_ok() { 0 } else { 1 });
            }
            let sw = system::Switch::Folders;
            let ok = system::Target::user()
                .and_then(|t| system::switch_exe(&t).map(|e| system::set(&t, sw, on, &e).is_ok()))
                .unwrap_or(false);
            std::process::exit(if ok { 0 } else { 1 });
        }
        _ => {}
    }
    tray::setup_sperre(look::KENNUNG);
    let mut args = parse_args();
    let mut picker = None;
    let standby = std::env::args().nth(1).as_deref() == Some("--auswahl-bereit");
    if standby {
        args = Args { tray: true, secondary: true, cmd: None };
    }
    if std::env::args().nth(1).as_deref() == Some("--auswahl") {
        let Some(p) = picker::Picker::from_args() else { return Ok(()) };
        picker = Some(p);
        args = Args { tray: false, secondary: true, cmd: None };
    }
    // Ziele, die Flink nicht anzeigen kann (Systemsteuerung …): gleich an den Windows-Explorer geben
    if let Some(tray::Cmd::Open(raw)) = &args.cmd {
        if !forward::can_show(raw) && forward::to_explorer(raw) {
            return Ok(());
        }
    }
    // Ein Prüfbild rührt das laufende Programm nicht an
    args.secondary |= devshot::an();
    // Eine Instanz: läuft Flink schon, bekommt es den Auftrag und dieser Start endet sofort.
    let after = std::env::args().skip_while(|a| a != "--nach").nth(1).and_then(|p| p.parse::<u32>().ok()).filter(|_| !args.secondary);
    if after.is_some() {
        tray::claim_after_update();
        args = Args { tray: false, secondary: false, cmd: None };
    } else if !args.secondary && !tray::claim() {
        if args.tray {
            return Ok(());
        }
        let msg = tray::encode(args.cmd.as_ref());
        let started = Instant::now();
        // Auch wenn das Hauptfenster gerade blockiert ist, nie einen zweiten Hook starten.
        args.secondary = true;
        while started.elapsed() < Duration::from_secs(30) {
            // Hat sich die andere inzwischen beendet, wird dieser Start die Hauptinstanz
            if tray::claim() {
                args.secondary = false;
                break;
            }
            // Erst senden, wenn sie zuhört: eine abgelaufene Nachricht käme doch noch an und öffnete ein zweites Fenster
            if tray::antwortet() && tray::send(&msg) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    tray::START_HIDDEN.store(args.tray, std::sync::atomic::Ordering::Relaxed);
    // OLE selbst starten (Zwischenablage, Ziehen & Ablegen); winits eigenes Drop-Ziel bleibt aus,
    // Flink meldet sein eigenes an (shellhost.rs).
    unsafe {
        let _ = windows::Win32::System::Ole::OleInitialize(None);
    }
    settings::take_over_old();
    let mut settings = Settings::load();
    if picker.is_some() {
        settings.view = Settings::picker_view(settings.view);
    }
    if args.secondary {
        let folder = if let Some(p) = &picker {
            p.folder()
        } else if let Some(tray::Cmd::Open(raw)) = &args.cmd {
            let path = PathBuf::from(raw);
            if path.is_dir() || places::is_virtual(&path) {
                args.cmd = None;
            }
            Some(path)
        } else {
            None
        };
        settings.for_window(folder);
        if standby || picker.is_some() {
            settings.maximized = false;
        }
    }
    // Gespeichert wird in Punkten der vergrößerten Oberfläche, beim Anlegen gilt die Vergrößerung noch nicht.
    // Ohne das Umrechnen würde das Fenster bei jedem Start wachsen.
    let zoom = (settings.ui_scale * gemeinsame_groesse(&settings, &look::Stand::laden())).clamp(0.5, 2.0);
    let mut vp = egui::ViewportBuilder::default()
        .with_title(flink_core::name::APP)
        .with_drag_and_drop(false)
        .with_inner_size(settings.window_size.map(|v| v * zoom))
        // Begrenzt wird nur in titlebar::einpassen, sonst bliebe unbemerkt, dass die gemerkte Größe nicht passt
        .with_clamp_size_to_monitor_size(false)
        .with_min_inner_size([760.0, 420.0]);
    if let Some(p) = settings.window_pos {
        vp = vp.with_position(p.map(|v| v * zoom));
    }
    if settings.maximized {
        vp = vp.with_maximized(true);
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../res/lunox-files-128.png")) {
        vp = vp.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport: devshot::verstecken(vp), ..Default::default() };
    // Paket 8: nur OpenGL statt aller Grafik-Schnittstellen. Gemessen: Start 0,32 statt 0,59–0,71 s,
    // Speicher ein Drittel (DX12 bzw. Vulkan laden deutlich mehr Treiber). `WGPU_BACKEND` setzt es um.
    let secondary = args.secondary;
    let mut start = Some((settings, picker, args.cmd));
    let mut versuch = |backends: Option<eframe::wgpu::Backends>| {
        let mut options = options.clone();
        if let (Some(b), eframe::egui_wgpu::WgpuSetup::CreateNew(c)) = (backends, &mut options.wgpu_options.wgpu_setup) {
            c.instance_descriptor.backends = b;
        }
        let start = &mut start;
        eframe::run_native(
            flink_core::name::APP,
            options,
            Box::new(move |cc| {
                let (settings, picker, cmd) = start.take().ok_or("Start schon verbraucht")?;
                grafik::beobachten(cc);
                let mut app = App::new(cc, settings, secondary, picker, after);
                if standby { picker::wait_for_dialog(cc.egui_ctx.clone()); }
                // Ordner oder Suche von der Befehlszeile (z. B. Doppelklick auf einen Ordner)
                match cmd {
                    Some(tray::Cmd::Search(_)) | None => {}
                    Some(c) => app.run_cmd(c),
                }
                Ok(Box::new(app))
            }),
        )
    };
    let vorgegeben = std::env::var_os("WGPU_BACKEND").is_some();
    let seit = Instant::now();
    let lauf = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut gestartet = versuch((!vorgegeben).then_some(eframe::wgpu::Backends::GL));
        // Ohne Grafiktreiber (virtuelle Maschine, Fernzugriff, frischer PC) gibt es kein OpenGL, DirectX 12
        // geht dort trotzdem. eframe behält die Ereignisschleife, darum klappt ein zweiter Lauf im selben Prozess.
        if gestartet.is_err() && !vorgegeben {
            gestartet = versuch(Some(eframe::wgpu::Backends::DX12));
        }
        gestartet
    }));
    let gestartet = lauf.unwrap_or_else(|panik| {
        let fenster = std::env::args().nth(1).as_deref() == Some("--fenster");
        grafik::abgestuerzt(panik, !secondary && !devshot::an(), fenster && !devshot::an(), seit.elapsed())
    });
    if let Err(e) = &gestartet {
        // bliebe es sonst stumm
        titlebar::meldung(&format!("Lunox Files kann nicht starten: {e}"));
    }
    gestartet
}
