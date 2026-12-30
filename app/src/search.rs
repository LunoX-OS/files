//! Suche (Paket 7, Stufe A): Umschalter "Dieser Ordner" / "Überall" unter der Werkzeugleiste und die
//! Trefferliste. Der Suchtext kommt aus dem Filterfeld (Strg+F). "Dieser Ordner" bleibt Standard und
//! filtert wie bisher; "Überall" sucht im Index aller festen Laufwerke (`flink_search`).
//!
//! Der Index startet erst beim ersten "Überall" (spart ~160 MB, solange niemand sucht) und lädt dann
//! den gespeicherten Stand sofort; ein frischer Durchlauf läuft im Hintergrund.

use crate::icons::{self, Icons};
use crate::tab::Tab;
use crate::view::{self, row_h};
use crate::{sys, App};
use egui::{pos2, vec2, Color32, CornerRadius, Key, Modifiers, Rect, Sense, Stroke, Ui};
use flink_core::sort::fold;
use flink_search::{Engine, EngineOptions, Hit, Order, Phase, SearchOptions, SearchResult};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LIMIT: usize = 5_000;
const HEADER_H: f32 = 28.0;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SortBy {
    #[default]
    Relevance,
    Name,
    Folder,
    Modified,
    Size,
}

#[derive(Default)]
pub struct PaneSearch {
    pub on: bool,
    tab_path: PathBuf,
    ran_query: String,
    ran_rev: u64,
    ran_hidden: bool,
    ran_at: Option<Instant>,
    force: bool,
    result: SearchResult,
    sort: SortBy,
    desc: bool,
    sel: HashSet<PathBuf>,
    focus: Option<usize>,
    anchor: Option<usize>,
    scroll_to: Option<usize>,
    scroll_off: f32,
    viewport_h: f32,
}

enum SAct {
    Open(PathBuf, bool),
    Reveal(PathBuf),
    Copy(Vec<PathBuf>, bool),
    CopyPath(Vec<PathBuf>),
    Recycle(Vec<PathBuf>),
}

pub struct Search {
    secondary: bool,
    engine: Option<Engine>,
    waker: flink_core::Waker,
    pub panes: [PaneSearch; 2],
    acts: Vec<(usize, SAct)>,
    /// Nach "Speicherort öffnen": diesen Namen im Ordner markieren, sobald er geladen ist.
    reveal: Option<(usize, PathBuf, String)>,
    /// `flink.exe --suche "text"`: startet direkt mit "Überall" und diesem Text.
    start_query: Option<String>,
    /// Paket 8: Fenster versteckt (eframe zeichnet trotzdem weiter) – keine Suche starten.
    pub paused: bool,
}

fn filter_id(p: usize) -> egui::Id {
    egui::Id::NULL.with(("filter", p))
}

impl Search {
    pub fn new(waker: flink_core::Waker, secondary: bool) -> Search {
        let mut args = std::env::args().skip_while(|a| a != "--suche").skip(1);
        let start_query = args.next();
        Search { secondary, engine: None, waker, panes: Default::default(), acts: Vec::new(), reveal: None, start_query, paused: false }
    }

    /// Paket 8: Fenster im Infobereich versteckt – Suchindex samt Hintergrund-Durchlauf beenden
    /// (sonst bleiben 250–400 MB und mehrere Kerne belegt, gemessen 13.12.). Fertige Indizes sind
    /// gespeichert; die nächste Suche lädt sie in ~0,1 s und läuft im Hintergrund neu durch.
    pub fn release(&mut self) {
        self.engine = None;
    }

    /// Paket 8: Suche aus einem weiteren Start (`flink.exe --suche …` bei laufender Instanz).
    pub fn start_with(&mut self, q: String) {
        self.start_query = Some(q);
    }

    pub fn active(&self, p: usize) -> bool {
        self.panes[p].on
    }

    pub fn selection(&self, p: usize) -> Vec<PathBuf> {
        let mut paths: Vec<_> = self.panes[p].sel.iter().cloned().collect();
        paths.sort();
        paths
    }

    fn engine(&mut self) -> &Engine {
        let w = self.waker.clone();
        self.engine.get_or_insert_with(|| {
            let mut options = EngineOptions::for_app(Some(w));
            if self.secondary {
                options.save = false;
            }
            Engine::start(options)
        })
    }

    pub fn mark_after_load(&mut self, pane: usize, path: &Path) {
        if let (Some(dir), Some(name)) = (path.parent(), path.file_name()) {
            self.panes[pane].on = false;
            self.reveal = Some((pane, dir.to_path_buf(), name.to_string_lossy().into_owned()));
        }
    }

    /// Leiste unter der Werkzeugleiste. Sichtbar, wenn gesucht/gefiltert wird oder das Feld Fokus hat.
    pub fn bar(&mut self, ui: &mut Ui, p: usize, tab: &mut Tab, show_hidden: bool) {
        let ctx = ui.ctx().clone();
        // Markieren nach "Speicherort öffnen".
        if let Some((rp, dir, name)) = self.reveal.clone() {
            if rp == p {
                if tab.path() != dir {
                    self.reveal = None;
                } else if let Some(pos) = tab.pos_of(&name, show_hidden) {
                    tab.move_focus(pos, false, false, show_hidden);
                    self.reveal = None;
                }
            }
        }
        if p == 0 && !self.paused {
            if let Some(q) = self.start_query.take() {
                tab.filter = q;
                tab.set_filter();
                let ps = &mut self.panes[0];
                ps.on = true;
                ps.tab_path = tab.path().to_path_buf();
                ps.force = true;
                self.engine();
            }
        }
        let ps = &mut self.panes[p];
        if ps.on && tab.path() != ps.tab_path {
            ps.on = false; // weggeklickt (Ordner gewechselt)
        }
        let focused = ui.memory(|m| m.has_focus(filter_id(p)));
        if !(ps.on || focused || !tab.filter.is_empty()) {
            return;
        }
        if ps.on {
            self.run(p, &tab.filter, show_hidden, &ctx);
        }
        let status = self.engine.as_ref().map(|e| e.status());
        let ps = &mut self.panes[p];
        let mut turn_on = false;
        egui::Panel::top(("suche", p)).show_separator_line(false).show(ui, |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if ui.selectable_label(!ps.on, "Dieser Ordner").on_hover_text("Nur den geöffneten Ordner filtern").clicked() {
                    ps.on = false;
                }
                if ui.selectable_label(ps.on, "Überall").on_hover_text("Alle Laufwerke durchsuchen (eigener Index)").clicked() && !ps.on {
                    turn_on = true;
                }
                ui.add_space(8.0);
                // Schnellfilter: ein Klick setzt bzw. entfernt den Ausdruck im Suchtext (gilt hier und „Überall“)
                let mut changed = false;
                for (label, token, tip) in QUICK {
                    let on = has_token(&tab.filter, token);
                    if ui.selectable_label(on, *label).on_hover_text(*tip).clicked() {
                        tab.filter = toggle_token(&tab.filter, token);
                        changed = true;
                    }
                }
                if changed {
                    tab.set_filter();
                    ps.force = true;
                }
                ui.add_space(8.0);
                let weak = ui.visuals().weak_text_color();
                if !ps.on {
                    let problems = tab.local_query.as_ref().map(|q| q.problems.clone()).unwrap_or_default();
                    let hint = if problems.is_empty() {
                        "Wörter, * und ?  ·  auch ext:pdf  size:>100mb  date:heute  typ:ordner".to_string()
                    } else {
                        format!("Nicht verstanden: {}  ·  Beispiele: ext:pdf  size:>100mb  date:woche", problems.join(" "))
                    };
                    ui.label(egui::RichText::new(hint).color(weak).small());
                    return;
                }
                let r = &ps.result;
                let mut text = if tab.filter.trim().is_empty() {
                    "Suchbegriff eingeben".to_string()
                } else if r.total > r.hits.len() {
                    format!("{} Treffer, die ersten {} angezeigt  ·  {:.0} ms", fmt_n(r.total), fmt_n(r.hits.len()), r.elapsed.as_secs_f64() * 1000.0)
                } else {
                    format!("{} Treffer  ·  {:.0} ms", fmt_n(r.total), r.elapsed.as_secs_f64() * 1000.0)
                };
                if !r.problems.is_empty() {
                    text.push_str(&format!("  ·  nicht verstanden: {}", r.problems.join(" ")));
                }
                ui.label(egui::RichText::new(text).color(weak));
                if let Some(st) = &status {
                    let scanning: Vec<String> = st
                        .iter()
                        .filter(|v| v.phase == Phase::Scanning || v.phase == Phase::Loading)
                        .map(|v| {
                            let d = v.root.to_string_lossy().trim_end_matches('\\').to_string();
                            if v.entries > 0 {
                                format!("{d} wird aufgefrischt")
                            } else {
                                format!("{d} wird indiziert: {}", fmt_n(v.scanned_entries))
                            }
                        })
                        .collect();
                    if !scanning.is_empty() {
                        ui.label(egui::RichText::new(format!("  ·  {}", scanning.join(", "))).color(crate::theme::accent_text()));
                        ui.ctx().request_repaint_after(Duration::from_millis(300));
                    }
                }
            });
            ui.add_space(2.0);
        });
        if turn_on {
            let ps = &mut self.panes[p];
            ps.on = true;
            ps.tab_path = tab.path().to_path_buf();
            ps.sel.clear();
            ps.focus = None;
            ps.force = true;
            self.engine();
            ui.memory_mut(|m| m.request_focus(filter_id(p)));
        }
    }

    /// Suche ausführen, wenn sich Text, Index oder "Versteckte" geändert haben.
    fn run(&mut self, p: usize, text: &str, show_hidden: bool, ctx: &egui::Context) {
        if self.paused {
            return;
        }
        let rev = self.engine().revision();
        let ps = &mut self.panes[p];
        let changed_text = ps.ran_query != text || ps.ran_hidden != show_hidden || ps.force;
        let changed_index = ps.ran_rev != rev;
        // Live-Änderungen höchstens alle 1,5 s einarbeiten, sonst springt die Liste ständig.
        let due = ps.ran_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(1500));
        if !changed_text && !(changed_index && due) {
            if changed_index {
                if let Some(t) = ps.ran_at {
                    ctx.request_repaint_after(Duration::from_millis(1500).saturating_sub(t.elapsed()));
                }
            }
            return;
        }
        let Some(engine) = self.engine.as_ref() else { return };
        let r = if text.trim().is_empty() {
            SearchResult { complete: engine.is_ready(), ..Default::default() }
        } else {
            let ps = &self.panes[p];
            let order = match ps.sort {
                SortBy::Name => Some((Order::Name, ps.desc)),
                SortBy::Modified => Some((Order::Modified, ps.desc)),
                SortBy::Size => Some((Order::Size, ps.desc)),
                _ => None,
            };
            engine.search(text, &SearchOptions { limit: LIMIT, show_hidden, scope: None, order })
        };
        let ps = &mut self.panes[p];
        let keep_focus = ps.focus.and_then(|f| ps.result.hits.get(f)).map(|h| h.path.clone());
        ps.result = r;
        sort_hits(&mut ps.result.hits, ps.sort, ps.desc, text);
        // Je Laufwerk kommen bis zu LIMIT der vordersten
        ps.result.hits.truncate(LIMIT);
        ps.focus = keep_focus.and_then(|k| ps.result.hits.iter().position(|h| h.path == k));
        let live: HashSet<&PathBuf> = ps.result.hits.iter().map(|h| &h.path).collect();
        ps.sel.retain(|s| live.contains(s));
        if changed_text {
            ps.scroll_to = Some(0);
            ps.focus = None;
            ps.anchor = None;
        }
        ps.ran_query = text.to_string();
        ps.ran_hidden = show_hidden;
        ps.ran_rev = rev;
        ps.ran_at = Some(Instant::now());
        ps.force = false;
    }

    /// Trefferliste anstelle der Ordnerliste.
    pub fn results_ui(&mut self, ui: &mut Ui, p: usize, icons: &mut Icons, colors: &crate::foldercolor::FolderColors) {
        let ps = &mut self.panes[p];
        let w_total = ui.available_width();
        let date_w = 140.0;
        let size_w = 96.0;
        let rest = (w_total - date_w - size_w).max(200.0);
        let name_w = (rest * 0.45).max(160.0);
        let folder_w = rest - name_w;
        let cols = [("Name", SortBy::Name, name_w), ("Ordner", SortBy::Folder, folder_w), ("Geändert", SortBy::Modified, date_w), ("Größe", SortBy::Size, size_w)];

        // Kopf
        let (hrect, _) = ui.allocate_exact_size(vec2(w_total, HEADER_H), Sense::hover());
        let mut x = hrect.left();
        let weak = ui.visuals().weak_text_color();
        for (label, key, w) in cols {
            let r = Rect::from_min_size(pos2(x, hrect.top()), vec2(w, HEADER_H));
            let resp = ui.interact(r, egui::Id::NULL.with(("such_kopf", p, label)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r.shrink(2.0), CornerRadius::same(6), crate::theme::pal().hover);
            }
            let arrow = if ps.sort == key { if ps.desc { " ▾" } else { " ▴" } } else { "" };
            let right = key == SortBy::Size;
            cell(ui.painter(), r, if right { x } else { x + if key == SortBy::Name { 32.0 } else { 10.0 } }, &format!("{label}{arrow}"), weak, right);
            if resp.clicked() {
                if ps.sort == key {
                    if ps.desc {
                        ps.sort = SortBy::Relevance;
                        ps.desc = false;
                    } else {
                        ps.desc = true;
                    }
                } else {
                    ps.sort = key;
                    ps.desc = false;
                }
                let q = ps.ran_query.clone();
                let keep = ps.focus.and_then(|f| ps.result.hits.get(f)).map(|h| h.path.clone());
                sort_hits(&mut ps.result.hits, ps.sort, ps.desc, &q);
                ps.focus = keep.and_then(|k| ps.result.hits.iter().position(|h| h.path == k));
                ps.anchor = ps.focus;
                // Mehr Treffer als gezeigt: neu holen, damit über alle sortiert wird
                ps.force |= ps.result.total > ps.result.hits.len();
            }
            x += w;
        }
        ui.painter().hline(hrect.x_range(), hrect.bottom() - 0.5, Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));

        let n = ps.result.hits.len();
        if n == 0 {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                let msg = if ps.ran_query.trim().is_empty() {
                    "Tippe oben ins Suchfeld, um alle Laufwerke zu durchsuchen."
                } else if !ps.result.complete {
                    "Der Index wird noch aufgebaut. Treffer erscheinen, sobald er fertig ist."
                } else {
                    "Keine Treffer."
                };
                ui.label(egui::RichText::new(msg).color(weak));
            });
            return;
        }

        let mut want = None;
        if let Some(pos) = ps.scroll_to.take() {
            let top = pos as f32 * row_h();
            if pos == 0 {
                want = Some(0.0);
            } else if top < ps.scroll_off {
                want = Some(top);
            } else if top + row_h() > ps.scroll_off + ps.viewport_h {
                want = Some(top + row_h() - ps.viewport_h);
            }
        }
        let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("such_liste", p));
        if let Some(o) = want {
            sa = sa.vertical_scroll_offset(o.max(0.0));
        }
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut acts: Vec<SAct> = Vec::new();
        let out = sa.show_rows(ui, row_h(), n, |ui, range| {
            let vis = ui.visuals().clone();
            for i in range {
                let h = ps.result.hits[i].clone();
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h()), Sense::hover());
                let resp = ui.interact(rect, egui::Id::NULL.with(("such_treffer", p, &h.path)), Sense::click());
                let selected = ps.sel.contains(&h.path);
                crate::theme::row_bg(ui.painter(), rect, selected, resp.hovered(), ps.focus == Some(i));
                let ext = if h.is_dir { "" } else { h.name.rsplit_once('.').map(|(_, e)| e).unwrap_or("") };
                paint_icon(ui, icons, &h, ext, if h.is_dir { colors.get(&h.path) } else { 0 }, pos2(rect.left() + 16.0, rect.center().y));
                let mut x = rect.left();
                let text = vis.text_color();
                let weak = vis.weak_text_color();
                cell(ui.painter(), Rect::from_min_size(pos2(x, rect.top()), vec2(name_w, row_h())), x + 32.0, &h.name, text, false);
                x += name_w;
                let folder = h.path.parent().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                cell(ui.painter(), Rect::from_min_size(pos2(x, rect.top()), vec2(folder_w, row_h())), x + 10.0, &folder, weak, false);
                x += folder_w;
                let ft = if h.modified > 0 { flink_core::model::unix_to_filetime(h.modified) } else { 0 };
                cell(ui.painter(), Rect::from_min_size(pos2(x, rect.top()), vec2(date_w, row_h())), x + 10.0, &sys::fmt_filetime(ft), weak, false);
                x += date_w;
                if !h.is_dir {
                    cell(ui.painter(), Rect::from_min_size(pos2(x, rect.top()), vec2(size_w, row_h())), x, &view::fmt_size(h.size), weak, true);
                }

                if resp.clicked() || (resp.secondary_clicked() && !selected) {
                    let m = ui.input(|i| i.modifiers);
                    click_select(ps, i, m.shift, m.command && resp.clicked());
                }
                if resp.double_clicked() {
                    acts.push(SAct::Open(h.path.clone(), h.is_dir));
                }
                let paths = selection_or(ps, &h.path);
                resp.on_hover_text_at_pointer(h.path.to_string_lossy()).context_menu(|ui| {
                    if ui.button("Öffnen").clicked() {
                        acts.push(SAct::Open(h.path.clone(), h.is_dir));
                        ui.close();
                    }
                    if ui.button("Speicherort öffnen   Strg+Enter").clicked() {
                        acts.push(SAct::Reveal(h.path.clone()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Kopieren   Strg+C").clicked() {
                        acts.push(SAct::Copy(paths.clone(), false));
                        ui.close();
                    }
                    if ui.button("Ausschneiden   Strg+X").clicked() {
                        acts.push(SAct::Copy(paths.clone(), true));
                        ui.close();
                    }
                    if ui.button("Pfad kopieren").clicked() {
                        acts.push(SAct::CopyPath(paths.clone()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("In den Papierkorb   Entf").clicked() {
                        acts.push(SAct::Recycle(paths.clone()));
                        ui.close();
                    }
                });
            }
        });
        ps.scroll_off = out.state.clamped_offset().y;
        ps.viewport_h = out.inner_rect.height();
        self.acts.extend(acts.into_iter().map(|a| (p, a)));
    }
}

fn selection_or(ps: &PaneSearch, path: &Path) -> Vec<PathBuf> {
    if ps.sel.contains(path) {
        let mut v: Vec<PathBuf> = ps.sel.iter().cloned().collect();
        v.sort();
        v
    } else {
        vec![path.to_path_buf()]
    }
}

fn click_select(ps: &mut PaneSearch, i: usize, shift: bool, toggle: bool) {
    let path = ps.result.hits[i].path.clone();
    if shift {
        let a = ps.anchor.unwrap_or(i).min(ps.result.hits.len().saturating_sub(1));
        let (lo, hi) = (a.min(i), a.max(i));
        ps.sel = ps.result.hits[lo..=hi].iter().map(|h| h.path.clone()).collect();
    } else if toggle {
        if !ps.sel.remove(&path) {
            ps.sel.insert(path);
        }
        ps.anchor = Some(i);
    } else {
        ps.sel.clear();
        ps.sel.insert(path);
        ps.anchor = Some(i);
    }
    ps.focus = Some(i);
}

fn paint_icon(ui: &Ui, icons: &mut Icons, h: &Hit, ext: &str, color: u8, center: egui::Pos2) {
    let tex = if color != 0 {
        icons.get_folder(color, 16.0)
    } else if !h.is_dir && icons::per_file_icon(ext) { icons.get_file(&h.path, 16.0) } else { icons.get_type(ext, h.is_dir, 16.0) };
    let r = Rect::from_center_size(center, vec2(16.0, 16.0));
    match tex {
        Some(t) => {
            ui.painter().image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => view::draw_icon(ui.painter(), center, 16.0, h.is_dir, ext, h.attrs & 0x2 != 0),
    }
}

fn cell(p: &egui::Painter, cell: Rect, x: f32, text: &str, color: Color32, right: bool) {
    let clip = cell.shrink2(vec2(4.0, 0.0));
    let font = egui::FontId::proportional(13.5);
    let pp = p.with_clip_rect(clip);
    if right {
        pp.text(pos2(cell.right() - 12.0, cell.center().y), egui::Align2::RIGHT_CENTER, text, font, color);
    } else {
        pp.text(pos2(x, cell.center().y), egui::Align2::LEFT_CENTER, text, font, color);
    }
}

fn fmt_n(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Relevanz: Name gleich dem ersten Suchwort, dann beginnt damit, dann Wortanfang, sonst;
/// innerhalb davon flach liegende zuerst, dann Name.
fn sort_hits(hits: &mut [Hit], by: SortBy, desc: bool, query: &str) {
    match by {
        SortBy::Relevance => {
            let word = query
                .split_whitespace()
                .find(|w| !w.contains(':') && !w.contains(['*', '?']))
                .map(fold)
                .unwrap_or_default();
            let rank = |h: &Hit| -> (u8, usize) {
                let k = fold(&h.name);
                let stem = k.rsplit_once('.').map(|(s, _)| s).unwrap_or(&k);
                let r = if word.is_empty() {
                    3
                } else if k == word || stem == word {
                    0
                } else if k.starts_with(&word) {
                    1
                } else if k.match_indices(&word).any(|(i, _)| i > 0 && !k.as_bytes()[i - 1].is_ascii_alphanumeric()) {
                    2
                } else {
                    3
                };
                (r, h.path.components().count())
            };
            hits.sort_by_cached_key(|h| (rank(h), fold(&h.name)));
        }
        SortBy::Name => hits.sort_by(|a, b| flink_core::natural_cmp(&a.name, &b.name)),
        SortBy::Folder => hits.sort_by(|a, b| {
            flink_core::natural_cmp(&a.path.parent().unwrap_or(Path::new("")).to_string_lossy(), &b.path.parent().unwrap_or(Path::new("")).to_string_lossy())
                .then_with(|| flink_core::natural_cmp(&a.name, &b.name))
        }),
        SortBy::Modified => hits.sort_by_key(|h| h.modified),
        SortBy::Size => hits.sort_by_key(|h| (!h.is_dir, h.size)),
    }
    if desc {
        hits.reverse();
    }
}

impl App {
    /// Tasten, solange "Überall" in der aktiven Hälfte an ist. Was hier verbraucht wird, erreicht
    /// die Ordnerliste nicht mehr.
    pub fn search_keys(&mut self, ctx: &egui::Context) {
        let p = self.active_pane;
        if !self.search.panes[p].on {
            return;
        }
        let in_field = ctx.memory(|m| m.has_focus(filter_id(p)));
        // Ein anderes Textfeld (Pfadleiste) hat die Tasten: Entf darf dann keinen Treffer löschen
        if ctx.egui_wants_keyboard_input() && !in_field {
            return;
        }
        let ctrl = Modifiers::COMMAND;
        let n = self.search.panes[p].result.hits.len();
        let (esc, enter, ctrl_enter, down, up, pgdn, pgup, shift) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Escape),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(ctrl, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::ArrowDown) || i.consume_key(Modifiers::SHIFT, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp) || i.consume_key(Modifiers::SHIFT, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::PageDown) || i.consume_key(Modifiers::SHIFT, Key::PageDown),
                i.consume_key(Modifiers::NONE, Key::PageUp) || i.consume_key(Modifiers::SHIFT, Key::PageUp),
                i.modifiers.shift,
            )
        });
        let (mut home, mut end, mut del, mut all, mut copy, mut cut, mut back, mut typed) = (false, false, false, false, false, false, false, String::new());
        if !in_field {
            ctx.input_mut(|i| {
                home = i.consume_key(Modifiers::NONE, Key::Home) || i.consume_key(Modifiers::SHIFT, Key::Home);
                end = i.consume_key(Modifiers::NONE, Key::End) || i.consume_key(Modifiers::SHIFT, Key::End);
                del = i.consume_key(Modifiers::NONE, Key::Delete);
                all = i.consume_key(ctrl, Key::A);
                back = i.consume_key(Modifiers::NONE, Key::Backspace);
                let _ = i.consume_key(Modifiers::NONE, Key::F2) || i.consume_key(Modifiers::NONE, Key::Space) || i.consume_key(ctrl, Key::Space);
                i.events.retain(|e| match e {
                    egui::Event::Copy => {
                        copy = true;
                        false
                    }
                    egui::Event::Cut => {
                        cut = true;
                        false
                    }
                    egui::Event::Paste(_) => false,
                    egui::Event::Text(t) => {
                        typed.push_str(t);
                        false
                    }
                    _ => true,
                });
            });
        }

        let page = ((self.search.panes[p].viewport_h / row_h()) as usize).max(1);
        let ps = &mut self.search.panes[p];
        let cur = ps.focus;
        let target = if down {
            Some(cur.map_or(0, |c| (c + 1).min(n.saturating_sub(1))))
        } else if up {
            Some(cur.map_or(0, |c| c.saturating_sub(1)))
        } else if pgdn {
            Some(cur.map_or(0, |c| (c + page).min(n.saturating_sub(1))))
        } else if pgup {
            Some(cur.map_or(0, |c| c.saturating_sub(page)))
        } else if home {
            Some(0)
        } else if end {
            Some(n.saturating_sub(1))
        } else {
            None
        };
        if let Some(t) = target.filter(|_| n > 0) {
            click_select(ps, t, shift, false);
            ps.scroll_to = Some(t);
            if in_field {
                ctx.memory_mut(|m| m.surrender_focus(filter_id(p)));
            }
        }
        if all {
            ps.sel = ps.result.hits.iter().map(|h| h.path.clone()).collect();
        }
        let focused = ps.focus.and_then(|f| ps.result.hits.get(f)).cloned();
        let sel: Vec<PathBuf> = match &focused {
            Some(h) => selection_or(ps, &h.path),
            None => ps.sel.iter().cloned().collect(),
        };
        if esc {
            let t = self.tab();
            if !t.filter.is_empty() {
                t.filter.clear();
                t.set_filter();
            } else {
                self.search.panes[p].on = false;
            }
            return;
        }
        if enter {
            if in_field {
                if n > 0 {
                    let ps = &mut self.search.panes[p];
                    click_select(ps, 0, false, false);
                    ps.scroll_to = Some(0);
                    ctx.memory_mut(|m| m.surrender_focus(filter_id(p)));
                }
            } else if let Some(h) = &focused {
                self.search.acts.push((p, SAct::Open(h.path.clone(), h.is_dir)));
            }
        }
        if ctrl_enter {
            if let Some(h) = &focused {
                self.search.acts.push((p, SAct::Reveal(h.path.clone())));
            }
        }
        if copy && !sel.is_empty() {
            self.search.acts.push((p, SAct::Copy(sel, false)));
        }
        // Ausschneiden und Löschen treffen nur das Markierte, nicht die bloße Zeile mit dem Rahmen
        let mut markiert: Vec<PathBuf> = self.search.panes[p].sel.iter().cloned().collect();
        markiert.sort();
        // Umschalt+Entf meldet egui als Ausschneiden
        if cut && !shift && !markiert.is_empty() {
            self.search.acts.push((p, SAct::Copy(markiert.clone(), true)));
        }
        if del && !markiert.is_empty() {
            self.search.acts.push((p, SAct::Recycle(markiert)));
        }
        if back {
            self.search.panes[p].on = false;
        }
        let typed: String = typed.chars().filter(|c| !c.is_control()).collect();
        if !typed.is_empty() {
            let t = self.tab();
            t.filter.push_str(&typed);
            t.set_filter();
            self.focus_filter = true;
        }
        self.apply_search_acts(ctx);
    }

    /// Aktionen aus Trefferliste und Tasten ausführen.
    pub fn apply_search_acts(&mut self, ctx: &egui::Context) {
        for (p, a) in std::mem::take(&mut self.search.acts) {
            self.active_pane = p;
            match a {
                SAct::Open(path, true) => {
                    self.search.panes[p].on = false;
                    let cache = &mut self.cache;
                    let pane = &mut self.panes[p];
                    pane.tabs[pane.active].go(path, cache, true);
                }
                SAct::Open(path, false) => {
                    if self.picker.is_some() {
                        let paths = self.search.selection(p);
                        if !paths.contains(&path) || !self.pick_many(&paths) { self.pick_file(path); }
                    } else if !sys::open_path(&path) {
                        self.tab().flash("Öffnen fehlgeschlagen");
                    }
                }
                SAct::Reveal(path) => {
                    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { continue };
                    self.search.panes[p].on = false;
                    let cache = &mut self.cache;
                    let pane = &mut self.panes[p];
                    pane.tabs[pane.active].go(dir.to_path_buf(), cache, true);
                    self.search.reveal = Some((p, dir.to_path_buf(), name.to_string_lossy().into_owned()));
                }
                SAct::Copy(paths, cut) => {
                    // Echte Dateien in die Zwischenablage, nicht nur ihre Pfade als Text
                    self.copy_paths(&paths, cut);
                }
                SAct::CopyPath(paths) => {
                    ctx.copy_text(paths.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n"));
                    self.tab().flash("Pfad kopiert");
                }
                SAct::Recycle(paths) => {
                    let n = paths.len();
                    if sys::recycle(&paths) {
                        let ps = &mut self.search.panes[p];
                        ps.result.hits.retain(|h| !paths.contains(&h.path));
                        ps.result.total = ps.result.total.saturating_sub(n);
                        ps.sel.clear();
                        ps.focus = ps.focus.map(|f| f.min(ps.result.hits.len().saturating_sub(1)));
                        self.tab().flash(format!("{n} Element(e) gelöscht"));
                    } else {
                        self.tab().flash("Löschen abgebrochen oder fehlgeschlagen");
                    }
                }
            }
        }
    }
}

/// Schnellfilter unter dem Suchfeld: (Beschriftung, Ausdruck, Hinweis).
const QUICK: &[(&str, &str, &str)] = &[
    ("Heute", "date:heute", "Heute geändert"),
    ("Bilder", "ext:jpg,jpeg,png,gif,webp,heic,bmp", "Bilder (jpg, png, gif, webp, heic, bmp)"),
    ("PDF", "ext:pdf", "Nur PDF-Dateien"),
    ("Groß", "size:>100mb", "Größer als 100 MB"),
    ("Ordner", "typ:ordner", "Nur Ordner"),
];

fn has_token(filter: &str, token: &str) -> bool {
    filter.split_whitespace().any(|t| t.eq_ignore_ascii_case(token))
}

fn toggle_token(filter: &str, token: &str) -> String {
    if has_token(filter, token) {
        filter.split_whitespace().filter(|t| !t.eq_ignore_ascii_case(token)).collect::<Vec<_>>().join(" ")
    } else if filter.trim().is_empty() {
        format!("{token} ")
    } else {
        format!("{} {token}", filter.trim_end())
    }
}

#[cfg(test)]
mod quick_tests {
    use super::*;

    #[test]
    fn quick_filter_toggles() {
        let a = toggle_token("bericht", "ext:pdf");
        assert_eq!(a, "bericht ext:pdf");
        assert!(has_token(&a, "EXT:PDF"));
        assert_eq!(toggle_token(&a, "ext:pdf"), "bericht");
        assert_eq!(toggle_token("", "typ:ordner"), "typ:ordner ");
        for (_, t, _) in QUICK {
            assert!(flink_search::Query::parse(t).problems.is_empty(), "{t}");
        }
    }
}
