//! Vorschaufenster rechts (Alt+P): Text/Code mit Farben, Bilder/PDF/Office/Video als Windows-Miniatur,
//! sonst großes Symbol plus Infos. Geladen wird im Hintergrund; nur die zuletzt gewählte Datei zählt.

use crate::view::{fmt_bytes_long, type_name};
use egui::text::{LayoutJob, TextFormat};
use egui::{vec2, Color32, FontId, TextureHandle, TextureOptions, Ui};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAX_TEXT: usize = 96 * 1024;
const MAX_LINES: usize = 1500;

pub enum Content {
    Loading,
    Text { lines: Vec<Vec<(String, Kind)>>, cut: bool },
    Image(TextureHandle),
    Icon(Option<TextureHandle>),
    Folder(Option<usize>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Plain,
    Keyword,
    Str,
    Number,
    Comment,
}

enum Loaded {
    Text(Vec<Vec<(String, Kind)>>, bool),
    Image(icons_img::Image),
    None,
    Folder(Option<usize>),
}

use flink_shell::icons as icons_img;

pub struct Preview {
    ctx: egui::Context,
    path: Option<PathBuf>,
    stamp: u64,
    content: Content,
    slot: Arc<Mutex<Option<(PathBuf, Loaded)>>>,
    info: Option<Info>,
}

struct Info {
    size: u64,
    modified: u64,
    is_dir: bool,
    ext: String,
}

pub fn is_text_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "txt" | "md" | "log" | "json" | "toml" | "yaml" | "yml" | "xml" | "html" | "htm" | "css" | "js" | "ts" | "tsx"
            | "jsx" | "rs" | "py" | "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "go" | "lua" | "luau" | "sh" | "cmd"
            | "bat" | "ps1" | "ini" | "cfg" | "conf" | "csv" | "sql" | "gradle" | "properties" | "svg" | "gitignore"
            | "lock" | "kt" | "rb" | "php" | "vue" | "mcmeta" | "lang" | "env"
    )
}

impl Preview {
    pub fn new(ctx: &egui::Context) -> Preview {
        Preview { ctx: ctx.clone(), path: None, stamp: 0, content: Content::Loading, slot: Arc::new(Mutex::new(None)), info: None }
    }

    /// Zeigt `target` (None = nichts gewählt). Startet bei Wechsel das Laden.
    pub fn set_target(&mut self, target: Option<(PathBuf, bool, u64, u64, String)>) {
        let key = target.as_ref().map(|t| (t.0.clone(), t.3));
        let cur = self.path.clone().map(|p| (p, self.stamp));
        if key == cur {
            return;
        }
        match target {
            None => {
                self.path = None;
                self.info = None;
                self.content = Content::Icon(None);
            }
            Some((path, is_dir, size, modified, ext)) => {
                self.path = Some(path.clone());
                self.stamp = modified;
                self.info = Some(Info { size, modified, is_dir, ext: ext.clone() });
                self.content = Content::Loading;
                // Ein noch laufender alter Faden schreibt in sein altes Fach und überschreibt nichts Neues
                self.slot = Default::default();
                let slot = self.slot.clone();
                let ctx = self.ctx.clone();
                std::thread::spawn(move || {
                    flink_shell::icons::init_com();
                    let loaded = load(&path, is_dir, &ext);
                    *slot.lock().unwrap() = Some((path, loaded));
                    ctx.request_repaint();
                });
            }
        }
    }

    fn poll(&mut self) {
        let Some(cur) = self.path.clone() else { return };
        let got = {
            let mut s = self.slot.lock().unwrap();
            match s.take() {
                Some((p, l)) if p == cur => Some(l),
                Some(other) => {
                    *s = None;
                    drop(other);
                    None
                }
                None => None,
            }
        };
        let Some(l) = got else { return };
        self.content = match l {
            Loaded::Text(lines, cut) => Content::Text { lines, cut },
            Loaded::Image(i) => {
                let ci = egui::ColorImage::from_rgba_premultiplied([i.w, i.h], &i.rgba);
                Content::Image(self.ctx.load_texture("vorschau", ci, TextureOptions::LINEAR))
            }
            Loaded::Folder(n) => Content::Folder(n),
            Loaded::None => {
                let is_dir = self.info.as_ref().is_some_and(|i| i.is_dir);
                let ext = self.info.as_ref().map(|i| i.ext.clone()).unwrap_or_default();
                let img = flink_shell::icons::type_icon(&ext, is_dir, flink_shell::icons::IconSize::ExtraLarge);
                Content::Icon(img.map(|i| {
                    let ci = egui::ColorImage::from_rgba_premultiplied([i.w, i.h], &i.rgba);
                    self.ctx.load_texture("vorschau-symbol", ci, TextureOptions::LINEAR)
                }))
            }
        };
    }

    pub fn ui(&mut self, ui: &mut Ui, extra_size: Option<u64>, hint: &str) {
        self.poll();
        let pl = crate::theme::pal();
        let feld = if crate::grund::an() { pl.field.gamma_multiply(0.55) } else { pl.field };
        let Some(path) = self.path.clone() else {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), egui::Sense::hover());
                ui.painter().rect_filled(r, egui::CornerRadius::same(18), feld);
                crate::theme::glyph(ui.painter(), r.center(), 26.0, crate::theme::Glyph::Document, pl.faint);
                ui.add_space(12.0);
                ui.label(egui::RichText::new(hint).color(pl.weak));
                ui.label(egui::RichText::new("Alt+P blendet die Vorschau aus").size(12.0).color(pl.faint));
            });
            return;
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        ui.add_space(8.0);
        ui.add(egui::Label::new(egui::RichText::new(&name).font(crate::theme::semibold(16.5)).color(pl.strong)).wrap());
        ui.add_space(6.0);
        if let Some(i) = &self.info {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                crate::theme::chip(ui, &type_name(&i.ext, i.is_dir), Some(if i.is_dir { crate::theme::Glyph::Folder } else { crate::theme::Glyph::Document }), crate::theme::accent_text());
                let size = if !i.is_dir { Some(i.size) } else { extra_size };
                if let Some(s) = size {
                    crate::theme::chip(ui, &fmt_bytes_long(s), None, pl.text);
                }
                crate::theme::chip(ui, &crate::sys::fmt_filetime(i.modified), Some(crate::theme::Glyph::Clock), pl.text);
            });
        }
        ui.add_space(10.0);
        let dark = ui.visuals().dark_mode;
        match &self.content {
            Content::Loading => {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| ui.label(egui::RichText::new("lädt …").weak()));
            }
            Content::Image(t) => {
                let avail = ui.available_size() - vec2(0.0, 6.0);
                let sz = t.size_vec2();
                let k = (avail.x / sz.x).min(avail.y / sz.y).min(1.0).max(0.05);
                ui.add_space(6.0);
                ui.vertical_centered(|ui| {
                    ui.add(egui::Image::new((t.id(), sz * k)).corner_radius(10));
                });
            }
            Content::Icon(t) => {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    if let Some(t) = t {
                        ui.add(egui::Image::new((t.id(), vec2(96.0, 96.0))));
                    }
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Keine Vorschau für diesen Dateityp").weak());
                });
            }
            Content::Folder(n) => {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    if let Some(n) = n {
                        ui.label(format!("{n} Elemente"));
                    }
                    ui.label(egui::RichText::new("Rechtsklick → „Größe berechnen“").weak());
                });
            }
            Content::Text { lines, cut } => {
                let card = ui.available_rect_before_wrap();
                ui.painter().rect_filled(card, egui::CornerRadius::same(10), feld);
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(card.shrink2(vec2(6.0, 8.0))));
                let ui = &mut ui;
                let font = FontId::monospace(12.5);
                let rh = ui.fonts_mut(|f| f.row_height(&font));
                // vor show_rows setzen: Es rechnet den Abstand selbst dazu
                ui.spacing_mut().item_spacing.y = 1.0;
                egui::ScrollArea::both().auto_shrink([false, false]).id_salt("vorschau_text").show_rows(ui, rh, lines.len() + usize::from(*cut), |ui, range| {
                    for i in range {
                        // der Hinweis ist eine eigene Zeile, sonst liegt er auf dem Rollbalken
                        if i == lines.len() {
                            ui.label(egui::RichText::new("… (gekürzt)").font(font.clone()).color(crate::theme::accent_text()));
                            continue;
                        }
                        let mut job = LayoutJob::default();
                        job.wrap.max_width = f32::INFINITY;
                        job.append(&format!("{:>4}  ", i + 1), 0.0, TextFormat { font_id: font.clone(), color: pl.faint, ..Default::default() });
                        for (t, k) in &lines[i] {
                            job.append(t, 0.0, TextFormat { font_id: font.clone(), color: color(*k, dark), ..Default::default() });
                        }
                        ui.add(egui::Label::new(job).extend());
                    }
                });
            }
        }
    }
}

fn color(k: Kind, dark: bool) -> Color32 {
    match (k, dark) {
        (Kind::Plain, true) => Color32::from_rgb(214, 218, 226),
        (Kind::Plain, false) => Color32::from_rgb(40, 44, 52),
        (Kind::Keyword, true) => Color32::from_rgb(198, 120, 221),
        (Kind::Keyword, false) => Color32::from_rgb(150, 50, 170),
        (Kind::Str, true) => Color32::from_rgb(152, 195, 121),
        (Kind::Str, false) => Color32::from_rgb(60, 130, 50),
        (Kind::Number, true) => Color32::from_rgb(229, 192, 123),
        (Kind::Number, false) => Color32::from_rgb(176, 110, 20),
        (Kind::Comment, true) => Color32::from_rgb(106, 115, 132),
        (Kind::Comment, false) => Color32::from_rgb(130, 138, 150),
    }
}

fn load(path: &Path, is_dir: bool, ext: &str) -> Loaded {
    if is_dir {
        let n = std::fs::read_dir(path).ok().map(|r| r.count());
        return Loaded::Folder(n);
    }
    if is_text_ext(ext) || ext.is_empty() {
        if let Some((txt, cut)) = read_text(path) {
            return Loaded::Text(highlight(&txt, ext), cut);
        }
        if is_text_ext(ext) {
            return Loaded::None;
        }
    }
    match flink_shell::icons::thumbnail(path, 640, true) {
        Some(i) => Loaded::Image(i),
        None => Loaded::None,
    }
}

fn read_text(path: &Path) -> Option<(String, bool)> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; MAX_TEXT];
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(_) => return None,
        }
    }
    buf.truncate(n);
    if buf.contains(&0) {
        return None; // Binärdatei
    }
    let mut s = String::from_utf8_lossy(&buf).into_owned();
    if let Some(stripped) = s.strip_prefix('\u{feff}') {
        s = stripped.to_string();
    }
    let cut = n == MAX_TEXT || s.lines().nth(MAX_LINES).is_some();
    Some((s, cut))
}

const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "trait", "match", "if", "else", "for", "while",
    "loop", "return", "break", "continue", "const", "static", "self", "Self", "super", "crate", "as", "in", "where",
    "async", "await", "move", "ref", "type", "unsafe", "def", "class", "import", "from", "pass", "with", "try",
    "except", "finally", "raise", "lambda", "yield", "None", "True", "False", "function", "var", "new", "this",
    "export", "default", "extends", "implements", "interface", "public", "private", "protected", "void", "int",
    "bool", "string", "true", "false", "null", "nil", "then", "end", "elseif", "local", "do", "not", "and", "or",
    "switch", "case", "namespace", "using", "package", "func", "defer", "select", "fi", "esac", "echo", "done",
];

fn line_comment(ext: &str) -> &'static [&'static str] {
    match ext.to_ascii_lowercase().as_str() {
        "py" | "toml" | "yaml" | "yml" | "sh" | "ps1" | "ini" | "cfg" | "conf" | "gitignore" | "rb" | "properties" | "env" => &["#"],
        "lua" | "luau" | "sql" => &["--"],
        "bat" | "cmd" => &["rem ", "REM ", "::"],
        "txt" | "md" | "log" | "csv" | "json" | "" => &[],
        _ => &["//"],
    }
}

fn highlight(text: &str, ext: &str) -> Vec<Vec<(String, Kind)>> {
    let comments = line_comment(ext);
    let plain = matches!(ext.to_ascii_lowercase().as_str(), "txt" | "log" | "csv" | "md" | "");
    let block = !matches!(ext.to_ascii_lowercase().as_str(), "py" | "toml" | "yaml" | "yml" | "sh" | "ps1" | "ini");
    let mut out = Vec::new();
    let mut in_block = false;
    for raw in text.lines().take(MAX_LINES) {
        let line = raw.replace('\t', "    ");
        if plain {
            out.push(vec![(line, Kind::Plain)]);
            continue;
        }
        let ch: Vec<char> = line.chars().collect();
        let mut v: Vec<(String, Kind)> = Vec::new();
        let push = |s: String, k: Kind, v: &mut Vec<(String, Kind)>| {
            if s.is_empty() {
                return;
            }
            if let Some(last) = v.last_mut() {
                if last.1 == k {
                    last.0.push_str(&s);
                    return;
                }
            }
            v.push((s, k));
        };
        let mut i = 0;
        while i < ch.len() {
            if in_block {
                let mut j = i;
                let mut closed = false;
                while j < ch.len() {
                    if ch[j] == '*' && ch.get(j + 1) == Some(&'/') {
                        j += 2;
                        closed = true;
                        break;
                    }
                    j += 1;
                }
                push(ch[i..j].iter().collect(), Kind::Comment, &mut v);
                i = j;
                in_block = !closed;
                continue;
            }
            let rest: String = ch[i..].iter().take(4).collect();
            if block && rest.starts_with("/*") {
                in_block = true;
                push("/*".into(), Kind::Comment, &mut v);
                i += 2;
                continue;
            }
            if comments.iter().any(|c| rest.starts_with(c)) {
                push(ch[i..].iter().collect(), Kind::Comment, &mut v);
                break;
            }
            let c = ch[i];
            if c == '"' || c == '\'' || c == '`' {
                let mut j = i + 1;
                while j < ch.len() {
                    if ch[j] == '\\' {
                        j += 2;
                        continue;
                    }
                    if ch[j] == c {
                        j += 1;
                        break;
                    }
                    j += 1;
                }
                let j = j.min(ch.len());
                // Apostroph in Rust-Lebensdauern / Wörtern nicht als Text werten, wenn nie geschlossen
                if c == '\'' && !(j > i + 1 && ch[j - 1] == '\'') {
                    push(c.to_string(), Kind::Plain, &mut v);
                    i += 1;
                } else {
                    push(ch[i..j].iter().collect(), Kind::Str, &mut v);
                    i = j;
                }
                continue;
            }
            if c.is_ascii_digit() {
                let mut j = i;
                while j < ch.len() && (ch[j].is_ascii_alphanumeric() || ch[j] == '.' || ch[j] == '_') {
                    j += 1;
                }
                push(ch[i..j].iter().collect(), Kind::Number, &mut v);
                i = j;
                continue;
            }
            if c.is_alphabetic() || c == '_' {
                let mut j = i;
                while j < ch.len() && (ch[j].is_alphanumeric() || ch[j] == '_') {
                    j += 1;
                }
                let w: String = ch[i..j].iter().collect();
                let k = if KEYWORDS.contains(&w.as_str()) { Kind::Keyword } else { Kind::Plain };
                push(w, k, &mut v);
                i = j;
                continue;
            }
            push(c.to_string(), Kind::Plain, &mut v);
            i += 1;
        }
        out.push(v);
    }
    out
}
