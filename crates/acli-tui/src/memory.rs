//! Keeps the remembered choices up to date.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use acli_app::Settings;
use acli_domain::ThemeSpec;

/// Time changes wait to be saved, so that a held key writes once.
const DEBOUNCE: Duration = Duration::from_millis(800);

/// Read-only facts from the configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// Path of the configuration file, as shown.
    pub config_file: String,
    /// Address of the server, without credentials.
    pub server: String,
}

/// What the interface starts with and where changes go.
pub struct Memory {
    /// Choices saved last time.
    pub settings: Settings,
    /// Start without animations, this run only.
    pub still: bool,
    /// Directory with the user's own art, which may not exist.
    pub art: Option<PathBuf>,
    /// Configuration the settings panel shows but does not change.
    pub about: About,
    /// The user's own themes, added to the built-in ones.
    pub themes: Vec<ThemeSpec>,
    /// Problems found while reading all this, to be shown.
    pub warnings: Vec<String>,
    /// Stores the choices; called only when they change.
    pub save: Box<dyn FnMut(&Settings)>,
}

/// Saves the choices shortly after they change.
pub(crate) struct Keeper {
    saved: Settings,
    changed: Option<Instant>,
    /// The animation level comes from outside and is not to be saved.
    pub(crate) forced: bool,
    save: Box<dyn FnMut(&Settings)>,
}

impl Keeper {
    pub(crate) fn new(memory: Memory) -> Self {
        Self {
            saved: memory.settings,
            changed: None,
            forced: memory.still,
            save: memory.save,
        }
    }

    /// Takes the current choices; `leaving` saves without waiting.
    pub(crate) fn keep(&mut self, mut now: Settings, leaving: bool, at: Instant) {
        if self.forced {
            now.motion = self.saved.motion;
        }
        if now == self.saved {
            self.changed = None;
            return;
        }
        let changed = *self.changed.get_or_insert(at);
        if leaving || at.saturating_duration_since(changed) >= DEBOUNCE {
            (self.save)(&now);
            self.saved = now;
            self.changed = None;
        }
    }
}
