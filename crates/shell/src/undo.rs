//! Eigene Rückgängig-Liste (Strg+Z) für Umbenennen, Verschieben, Kopieren und Neu.
//! Löschen geht über den Papierkorb und wird dort wiederhergestellt (nicht hier).

use std::io;
use std::path::PathBuf;

use crate::rename;

#[derive(Clone, Debug)]
pub enum Action {
    /// Umbenannt: (alt, neu)
    Rename(Vec<(PathBuf, PathBuf)>),
    /// Verschoben: (alter Ort, neuer Ort)
    Move(Vec<(PathBuf, PathBuf)>),
    /// Kopiert oder neu angelegt: die entstandenen Pfade (Undo = in den Papierkorb)
    Create(Vec<PathBuf>),
}

impl Action {
    pub fn describe(&self) -> String {
        match self {
            Action::Rename(v) => format!("Umbenennen ({})", v.len()),
            Action::Move(v) => format!("Verschieben ({})", v.len()),
            Action::Create(v) => format!("Neu/Kopie ({})", v.len()),
        }
    }
}

#[derive(Default)]
pub struct UndoStack {
    items: Vec<Action>,
}

const MAX: usize = 100;

impl UndoStack {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&mut self, a: Action) {
        self.items.push(a);
        if self.items.len() > MAX {
            self.items.remove(0);
        }
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn peek(&self) -> Option<&Action> {
        self.items.last()
    }

    /// Macht die letzte Aktion rückgängig. `Ok(None)`: nichts zu tun.
    /// Schlägt eine Rücknahme fehl, bleibt die Aktion in der Liste.
    pub fn undo(&mut self) -> io::Result<Option<Action>> {
        let Some(a) = self.items.last().cloned() else { return Ok(None) };
        match &a {
            Action::Rename(pairs) => {
                let rev: Vec<_> = pairs.iter().map(|(f, t)| (t.clone(), f.clone())).collect();
                rename::rename_pairs(&rev)?;
            }
            Action::Move(pairs) => {
                for (from, to) in pairs {
                    if !to.exists() {
                        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} fehlt", to.display())));
                    }
                    if from.exists() {
                        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} existiert schon", from.display())));
                    }
                    std::fs::rename(to, from)?;
                }
            }
            Action::Create(paths) => {
                let existing: Vec<PathBuf> = paths.iter().filter(|p| p.exists()).cloned().collect();
                #[cfg(windows)]
                if !existing.is_empty() {
                    let job = crate::fileop::Job::recycle(existing).quiet();
                    let ctrl = std::sync::Arc::new(crate::fileop::Control::default());
                    crate::fileop::run_blocking(&job, &ctrl).map_err(|e| io::Error::other(e.to_string()))?;
                }
                #[cfg(not(windows))]
                let _ = existing;
            }
        }
        self.items.pop();
        Ok(Some(a))
    }
}
