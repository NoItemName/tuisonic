//! Keeps the remembered choices up to date.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use rusonic_cli_app::{Queue, Settings, Snapshot};
use rusonic_cli_domain::ThemeSpec;

use crate::Keymap;

/// Time changes wait to be saved, so that a held key writes once.
const DEBOUNCE: Duration = Duration::from_millis(800);
/// How often the position of the song is saved while it plays.
const POSITION_EVERY: Duration = Duration::from_secs(15);

/// The queue kept from one session to the next.
#[derive(Default)]
pub struct QueueMemory {
    /// What was saved last time.
    pub saved: Option<Snapshot>,
    /// Stores it; called only when it changes. It must not block for long.
    pub save: Option<Box<dyn FnMut(Snapshot)>>,
}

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
    /// The keys, with the changes of the configuration.
    pub keys: Keymap,
    /// Stores the choices; called only when they change.
    pub save: Box<dyn FnMut(&Settings)>,
    /// The queue of the last session and where to keep this one.
    pub queue: QueueMemory,
}

/// Revision of the queue, current entry and whole seconds of its position.
type Key = (u64, Option<usize>, u64);

fn key(queue: &Queue, position: Duration) -> Key {
    (queue.revision(), queue.current, position.as_secs())
}

/// Saves the queue when it changes, and the position now and then.
pub(crate) struct QueueKeeper {
    saved: Key,
    changed: Option<Instant>,
    /// The last snapshot and its revision, so that songs are copied once.
    last: Option<(u64, Snapshot)>,
    save: Box<dyn FnMut(Snapshot)>,
}

impl QueueKeeper {
    /// Starts from the queue as it is now, which needs no saving.
    pub(crate) fn new(queue: &Queue, position: Duration, save: Box<dyn FnMut(Snapshot)>) -> Self {
        Self {
            saved: key(queue, position),
            changed: None,
            last: None,
            save,
        }
    }

    /// Saves if it is time to; `leaving` saves without waiting.
    pub(crate) fn keep(&mut self, queue: &Queue, position: Duration, leaving: bool, at: Instant) {
        let now = key(queue, position);
        if now == self.saved {
            self.changed = None;
            return;
        }
        let changed = *self.changed.get_or_insert(at);
        let moved_on = (now.0, now.1) != (self.saved.0, self.saved.1);
        let wait = if moved_on { DEBOUNCE } else { POSITION_EVERY };
        if !leaving && at.saturating_duration_since(changed) < wait {
            return;
        }
        let mut snapshot = match self.last.take() {
            Some((revision, kept)) if revision == now.0 => kept,
            _ => {
                let (songs, order) = queue.contents();
                Snapshot {
                    songs,
                    order,
                    ..Snapshot::default()
                }
            }
        };
        snapshot.current = queue.current;
        snapshot.position = position;
        (self.save)(snapshot.clone());
        self.last = Some((now.0, snapshot));
        self.saved = now;
        self.changed = None;
    }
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
