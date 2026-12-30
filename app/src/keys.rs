//! Tastatur: Pfeile, Enter, Rücktaste, Tippen springt zum Namen, F2, Entf, Strg+…, Alt+Pfeile, F5.

use crate::settings::ViewMode;
use crate::shellhost::{take_history, History};
use crate::tab::PathEdit;
use crate::{view, App};
use egui::{Key, Modifiers};
use std::time::{Duration, Instant};

impl App {
    pub fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::T)) {
            self.restore_tab();
            return;
        }
        if !ctx.egui_wants_keyboard_input() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D)) {
                let path = self.tab().path().to_path_buf();
                let add = !crate::settings::pinned(&self.settings.pins,&path);
                if !add || !crate::places::is_virtual(&path) { self.change_pin(&path,add); }
                return;
            }
            let numbers = [Key::Num1,Key::Num2,Key::Num3,Key::Num4,Key::Num5,Key::Num6,Key::Num7,Key::Num8,Key::Num9];
            if let Some(index) = ctx.input_mut(|i| numbers.iter().position(|k| i.consume_key(Modifiers::ALT,*k))) {
                if let Some(folder) = self.settings.pins.get(index) {
                    self.visit(folder.into());
                }
                return;
            }
        }
        // Strg+V kommt bei reinen Dateien in der Zwischenablage nicht als egui-Ereignis an,
        // deshalb meldet die Fenster-Unterklasse die Taste selbst (Paket 6).
        let paste_key = self.paste_key;
        self.search_keys(ctx);
        let sh = self.settings.show_hidden;
        let ctrl = Modifiers::COMMAND;
        let (new_tab, close_tab, prev, next, split, find, loc, reload) = ctx.input_mut(|i| {
            (
                i.consume_key(ctrl, Key::T),
                i.consume_key(ctrl, Key::W),
                i.consume_key(ctrl | Modifiers::SHIFT, Key::Tab),
                i.consume_key(ctrl, Key::Tab),
                i.consume_key(Modifiers::NONE, Key::F3),
                i.consume_key(ctrl, Key::F),
                i.consume_key(ctrl, Key::L) || i.consume_key(Modifiers::ALT, Key::D) || i.consume_key(Modifiers::NONE, Key::F4),
                i.consume_key(Modifiers::NONE, Key::F5),
            )
        });
        let p = self.active_pane;
        if new_tab {
            let path = self.tab().path().to_path_buf();
            self.new_tab(p, path);
        }
        if close_tab {
            let idx = self.panes[p].active;
            self.close_tab(p, idx);
        }
        if next || prev {
            let pane = &mut self.panes[p];
            let n = pane.tabs.len();
            pane.active = if next { (pane.active + 1) % n } else { (pane.active + n - 1) % n };
        }
        if split {
            self.toggle_split();
        }
        if find {
            self.focus_filter = true;
        }
        if loc {
            let t = self.tab();
            let text = t.path().to_string_lossy().into_owned();
            t.path_edit = Some(PathEdit {
                text,
                first: true,
                suggestions: Vec::new(),
                last_text: String::new(), pending: None,
                error: false,
                sug_rect: egui::Rect::NOTHING,
            });
        }
        if reload {
            let path = self.tab().path().to_path_buf();
            self.git.forget(&path);
            self.tab().reload();
        }

        let (alt_l, alt_r, alt_u, alt_p) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::ALT, Key::ArrowLeft),
                i.consume_key(Modifiers::ALT, Key::ArrowRight),
                i.consume_key(Modifiers::ALT, Key::ArrowUp),
                i.consume_key(Modifiers::ALT, Key::P),
            )
        });
        if alt_p {
            self.settings.preview = !self.settings.preview;
        }
        {
            let cache = &mut self.cache;
            let pane = &mut self.panes[self.active_pane];
            let t = &mut pane.tabs[pane.active];
            let mut history = take_history();
            if alt_l && !history.contains(&History::Back) {
                history.push(History::Back);
            }
            if alt_r && !history.contains(&History::Forward) {
                history.push(History::Forward);
            }
            for direction in history {
                match direction {
                    History::Back => t.go_back(cache),
                    History::Forward => t.go_forward(cache),
                }
            }
            if alt_u {
                t.go_up(cache);
            }
        }

        if ctx.egui_wants_keyboard_input() {
            return;
        }

        // Kopieren / Ausschneiden / Einfügen kommen als eigene Ereignisse
        let (copy, cut, paste, undo, all) = ctx.input_mut(|i| {
            let (mut copy, mut cut, mut paste) = (false, false, false);
            for e in &i.events {
                match e {
                    egui::Event::Copy => copy = true,
                    egui::Event::Cut => cut = true,
                    egui::Event::Paste(_) => paste = true,
                    _ => {}
                }
            }
            (copy, cut, paste, i.consume_key(ctrl, Key::Z), i.consume_key(ctrl, Key::A))
        });
        if copy {
            self.do_copy(ctx, false);
        }
        // Umschalt+Entf meldet egui als Ausschneiden
        if cut && !ctx.input(|i| i.modifiers.shift) {
            self.do_copy(ctx, true);
        }
        if (paste || paste_key) && !self.search.panes[self.active_pane].on {
            self.do_paste();
        }
        if undo {
            self.do_undo();
        }
        if all {
            self.tab().select_all(sh);
        }

        let mode = self.settings.view;
        let (mods, down, up, left, right, home, end, pgdn, pgup, enter, back, del, f2, space, esc, texts) = ctx.input(|i| {
            let texts: String = i
                .events
                .iter()
                .filter_map(|e| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None })
                .collect();
            (
                i.modifiers,
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::Home),
                i.key_pressed(Key::End),
                i.key_pressed(Key::PageDown),
                i.key_pressed(Key::PageUp),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Backspace),
                i.key_pressed(Key::Delete),
                i.key_pressed(Key::F2),
                i.key_pressed(Key::Space),
                i.key_pressed(Key::Escape),
                texts,
            )
        });
        if mods.alt {
            return;
        }
        let tiles = mode != ViewMode::Details;
        {
            let t = self.tab();
            let n = t.view(sh).len();
            if n > 0 {
                let cur = t.focus_pos(sh);
                let cols = t.cols.max(1);
                let row_h = match mode {
                    ViewMode::Details => view::row_h(),
                    ViewMode::TilesLarge => 122.0,
                    ViewMode::TilesMedium => 52.0,
                };
                let page = ((t.viewport_h / row_h) as usize).max(1) * cols;
                let target: Option<usize> = if down {
                    Some(cur.map_or(0, |c| (c + cols).min(n - 1)))
                } else if up {
                    Some(cur.map_or(0, |c| if c >= cols { c - cols } else { c }))
                } else if tiles && left {
                    Some(cur.map_or(0, |c| c.saturating_sub(1)))
                } else if tiles && right {
                    Some(cur.map_or(0, |c| (c + 1).min(n - 1)))
                } else if home {
                    Some(0)
                } else if end {
                    Some(n - 1)
                } else if pgdn {
                    Some(cur.map_or(0, |c| (c + page).min(n - 1)))
                } else if pgup {
                    Some(cur.map_or(0, |c| c.saturating_sub(page)))
                } else {
                    None
                };
                if let Some(pos) = target {
                    t.move_focus(pos, mods.shift, mods.command, sh);
                }
                if space && mods.command {
                    if let Some(name) = cur.and_then(|c| t.name_at(c, sh)) {
                        if !t.sel.remove(&name) {
                            t.sel.insert(name.clone());
                        }
                        t.anchor = Some(name);
                    }
                }
                // Tippen springt zum Namen
                let typed: String = texts.chars().filter(|c| !c.is_control()).collect();
                if !typed.is_empty() && !mods.command {
                    if t.type_at.elapsed() > Duration::from_millis(1000) {
                        t.type_buf.clear();
                    }
                    t.type_at = Instant::now();
                    let c0 = typed.chars().next();
                    let repeat = !t.type_buf.is_empty() && t.type_buf.chars().all(|c| Some(c) == c0);
                    t.type_buf.push_str(&typed);
                    if !t.type_buf.trim().is_empty() {
                        let key = flink_core::sort::fold(&t.type_buf);
                        let one = flink_core::sort::fold(&typed.chars().take(1).collect::<String>());
                        let single = t.type_buf.chars().count() == 1;
                        let start = if single || repeat { cur.map_or(0, |c| c + 1) } else { cur.unwrap_or(0) };
                        let l = t.folder.listing();
                        let v = t.view(sh);
                        let find = |k: &str| (0..n).map(|j| (start + j) % n).find(|&j| l.key(v[j]).starts_with(k));
                        let found = find(&key).or_else(|| if repeat { find(&one) } else { None });
                        if let Some(k) = found {
                            t.move_focus(k, false, false, sh);
                        }
                    }
                }
            }
            if esc {
                if !t.filter.is_empty() {
                    t.filter.clear();
                    t.set_filter();
                } else {
                    t.sel.clear();
                    // sonst träfen Entf und Strg+X noch die zuletzt angeklickte Datei
                    t.focus = None;
                }
            }
        }
        if enter && mods.command && mods.shift {
            self.run_focused_as_admin();
        } else if enter {
            self.open_selection();
        }
        if back {
            let cache = &mut self.cache;
            let pane = &mut self.panes[p];
            let t = &mut pane.tabs[pane.active];
            if t.back.is_empty() {
                t.go_up(cache);
            } else {
                t.go_back(cache);
            }
        }
        if del {
            self.do_recycle();
        }
        if f2 {
            self.start_rename();
        }
    }
}
