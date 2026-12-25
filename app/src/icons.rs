//! Symbole, Miniaturen und Ordnergrößen im Hintergrund laden. Der Zeichen-Thread wartet nie:
//! `get_*` liefert die Textur, wenn sie da ist, sonst `None` (dann wird das gezeichnete Symbol benutzt)
//! und merkt die Anfrage vor. Am Bildende ersetzt `end_frame` die Warteschlange durch genau das,
//! was gerade sichtbar ist - was weggescrollt wurde, wird nicht mehr geladen.

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use flink_shell::icons::{self, IconSize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    Type { ext: String, dir: bool, size: IconSize },
    File { path: PathBuf, size: IconSize },
    Thumb { path: PathBuf, modified: u64, px: i32 },
    /// Eingefärbtes Ordnersymbol (Index in `foldercolor::COLORS`).
    Folder { color: u8, size: IconSize },
}

#[derive(Default)]
struct Queue {
    todo: Vec<Key>,
    inflight: HashSet<Key>,
    stop: bool,
}

struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
}

type Done = (Key, Option<icons::Image>);

const MAX_THUMBS: usize = 800;

pub struct Icons {
    ctx: Context,
    shared: Arc<Shared>,
    rx: std::sync::mpsc::Receiver<Done>,
    tex: HashMap<Key, Option<TextureHandle>>,
    thumb_order: VecDeque<Key>,
    wanted: Vec<Key>,
    wanted_set: HashSet<Key>,
    last_wanted: Vec<Key>,
}

impl Icons {
    pub fn new(ctx: &Context) -> Icons {
        let shared = Arc::new(Shared { q: Mutex::new(Queue::default()), cv: Condvar::new() });
        let (tx, rx) = std::sync::mpsc::channel::<Done>();
        for _ in 0..3 {
            let (sh, tx, ctx) = (shared.clone(), tx.clone(), ctx.clone());
            std::thread::spawn(move || worker(sh, tx, ctx));
        }
        Icons {
            ctx: ctx.clone(),
            shared,
            rx,
            tex: HashMap::new(),
            thumb_order: VecDeque::new(),
            wanted: Vec::new(),
            wanted_set: HashSet::new(),
            last_wanted: Vec::new(),
        }
    }

    /// Am Anfang jedes Bildes aufrufen: fertige Bilder abholen.
    pub fn begin_frame(&mut self) {
        while let Ok((key, img)) = self.rx.try_recv() {
            let tex = img.map(|i| {
                let ci = ColorImage::from_rgba_premultiplied([i.w, i.h], &i.rgba);
                self.ctx.load_texture("sym", ci, TextureOptions::LINEAR)
            });
            if matches!(key, Key::Thumb { .. }) {
                self.thumb_order.push_back(key.clone());
                while self.thumb_order.len() > MAX_THUMBS {
                    if let Some(old) = self.thumb_order.pop_front() {
                        self.tex.remove(&old);
                    }
                }
            }
            self.tex.insert(key, tex);
        }
        self.wanted.clear();
        self.wanted_set.clear();
    }

    fn get(&mut self, key: Key) -> Option<&TextureHandle> {
        if !self.tex.contains_key(&key) && self.wanted_set.insert(key.clone()) {
            self.wanted.push(key.clone());
        }
        self.tex.get(&key).and_then(|t| t.as_ref())
    }

    /// Symbol für Endung/Ordner. `px` = gewünschte Größe in echten Bildschirmpunkten.
    pub fn get_type(&mut self, ext: &str, dir: bool, px: f32) -> Option<&TextureHandle> {
        let size = pick(px * self.ctx.pixels_per_point());
        let ext = if dir { String::new() } else { ext.to_lowercase() };
        self.get(Key::Type { ext, dir, size })
    }

    /// Ordnersymbol in eigener Farbe.
    pub fn get_folder(&mut self, color: u8, px: f32) -> Option<&TextureHandle> {
        let size = pick(px * self.ctx.pixels_per_point());
        self.get(Key::Folder { color, size })
    }

    /// Symbol genau dieser Datei (exe, lnk, ico).
    pub fn get_file(&mut self, path: &Path, px: f32) -> Option<&TextureHandle> {
        let size = pick(px * self.ctx.pixels_per_point());
        self.get(Key::File { path: path.to_path_buf(), size })
    }

    /// Miniatur. `None` = (noch) keine; ob es überhaupt eine gibt, zeigt [`Icons::thumb_failed`].
    pub fn get_thumb(&mut self, path: &Path, modified: u64, px: i32) -> Option<&TextureHandle> {
        self.get(Key::Thumb { path: path.to_path_buf(), modified, px })
    }

    pub fn thumb_failed(&self, path: &Path, modified: u64, px: i32) -> bool {
        matches!(self.tex.get(&Key::Thumb { path: path.to_path_buf(), modified, px }), Some(None))
    }

    /// Am Ende jedes Bildes: Warteschlange = nur was sichtbar und noch nicht geladen ist.
    pub fn end_frame(&mut self) {
        if self.wanted == self.last_wanted {
            return;
        }
        self.last_wanted = self.wanted.clone();
        let mut q = self.shared.q.lock().unwrap();
        let wanted: Vec<Key> = self.wanted.iter().filter(|k| !q.inflight.contains(*k)).cloned().collect();
        q.todo = wanted;
        drop(q);
        self.shared.cv.notify_all();
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        self.shared.q.lock().unwrap().stop = true;
        self.shared.cv.notify_all();
    }
}

fn pick(px: f32) -> IconSize {
    if px <= 17.0 {
        IconSize::Small
    } else if px <= 33.0 {
        IconSize::Large
    } else {
        IconSize::ExtraLarge
    }
}

fn worker(sh: Arc<Shared>, tx: std::sync::mpsc::Sender<Done>, ctx: Context) {
    icons::init_com();
    loop {
        let key = {
            let mut q = sh.q.lock().unwrap();
            loop {
                if q.stop {
                    return;
                }
                if !q.todo.is_empty() {
                    let k = q.todo.remove(0);
                    q.inflight.insert(k.clone());
                    break k;
                }
                q = sh.cv.wait(q).unwrap();
            }
        };
        let img = match &key {
            Key::Type { ext, dir, size } => icons::type_icon(ext, *dir, *size),
            Key::File { path, size } => icons::file_icon(path, *size),
            Key::Thumb { path, px, .. } => icons::thumbnail(path, *px, false),
            Key::Folder { color, size } => icons::type_icon("", true, *size).map(|mut i| {
                recolor(&mut i.rgba, crate::foldercolor::COLORS[*color as usize].1);
                i
            }),
        };
        sh.q.lock().unwrap().inflight.remove(&key);
        if tx.send((key, img)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

/// Färbt das gelbe Windows-Ordnersymbol um: Helligkeit bleibt, Farbton wird ersetzt (Werte sind vormultipliziert).
fn recolor(rgba: &mut [u8], color: [u8; 3]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as f32;
        if a == 0.0 {
            continue;
        }
        let lum = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32) / a;
        let k = lum / 0.77;
        for c in 0..3 {
            px[c] = (color[c] as f32 * k * a / 255.0).min(a) as u8;
        }
    }
}

/// Gibt es für diese Endung ein Symbol pro Datei (statt pro Endung)?
pub fn per_file_icon(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "exe" | "lnk" | "ico" | "msi" | "scr" | "url" | "cur")
}

/// Bilder und Videos bekommen in der Kachelansicht eine Miniatur.
pub fn has_thumb(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "heic" | "avif" | "jfif" | "ico"
            | "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "m4v" | "mpg" | "mpeg"
    )
}
