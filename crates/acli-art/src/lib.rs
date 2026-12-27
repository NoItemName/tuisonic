//! Pixel art library: hand-drawn characters and scenes that follow the music.
//! The file format is documented in `docs/SPRITES.md`.

use std::path::Path;
use std::time::Duration;

use ratatui::{buffer::Buffer, layout::Rect};

mod library;
mod random;

use library::Library;
use random::{Picker, Rng};

/// What the character should be doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    /// Nothing special.
    #[default]
    Idle,
    /// Music is playing.
    Dance,
    /// Paused.
    Sleep,
    /// No connection.
    Offline,
    /// Searching or loading.
    Search,
    /// Celebrating.
    Happy,
}

/// What the music is doing right now. Levels go from 0.0 to 1.0.
#[derive(Clone, Copy, Debug, Default)]
pub struct Audio {
    /// Overall level.
    pub level: f32,
    /// Low frequencies.
    pub bass: f32,
    /// High frequencies.
    pub treble: f32,
    /// A beat was detected in this frame.
    pub beat: bool,
}

/// Kind of art.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A small animated figure.
    Character,
    /// A background with ambience.
    Scene,
}

/// One item of the library.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Character or scene.
    pub kind: Kind,
    /// Unique name within its kind: the file or folder name.
    pub name: String,
    /// Display name.
    pub title: String,
    /// Tags.
    pub tags: Vec<String>,
    /// Whether it comes from the user's own folder.
    pub personal: bool,
}

/// The library plus whatever is on stage now.
#[derive(Debug, Default)]
pub struct Stage {
    entries: Vec<Entry>,
    library: Library,
    rng: Rng,
    character: Picker,
    scene: Picker,
}

impl Stage {
    /// Loads the built-in library and, when given, the personal folder holding
    /// `sprites/` and `scenes/`. Invalid files are skipped and described in the
    /// returned warnings.
    pub fn load(personal: Option<&Path>) -> (Self, Vec<String>) {
        let mut library = Library::load(personal);
        let warnings = std::mem::take(&mut library.warnings);
        let mut stage = Self {
            entries: library.entries(),
            library,
            ..Self::default()
        };
        stage.shuffle();
        (stage, warnings)
    }

    /// Everything available, characters first, sorted by title.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Name on stage now.
    pub fn current(&self, kind: Kind) -> Option<&str> {
        self.picker(kind).current.as_deref()
    }

    /// Whether that kind changes at random.
    pub fn is_random(&self, kind: Kind) -> bool {
        !self.picker(kind).pinned
    }

    /// Pins one item, or goes back to random with `None`.
    pub fn select(&mut self, kind: Kind, name: Option<&str>) {
        let known = |name: &str| {
            self.entries
                .iter()
                .any(|e| e.kind == kind && e.name == name)
        };
        if name.is_some_and(|name| !known(name)) {
            return;
        }
        let picker = match kind {
            Kind::Character => &mut self.character,
            Kind::Scene => &mut self.scene,
        };
        picker.pinned = name.is_some();
        if let Some(name) = name {
            picker.current = Some(name.to_owned());
        }
    }

    /// Picks other random art right now, without repeating until all were seen.
    /// Pinned kinds do not change.
    pub fn shuffle(&mut self) {
        self.character
            .next(&mut self.rng, self.library.characters.keys());
        self.scene.next(&mut self.rng, self.library.scenes.keys());
    }

    /// Draws the scene over the whole `area` and the character inside
    /// `character_area`. `now` is the time since the program started; it drives
    /// every animation, so the same value draws the same frame.
    pub fn render(
        &mut self,
        buf: &mut Buffer,
        area: Rect,
        character_area: Rect,
        mood: Mood,
        audio: &Audio,
        now: Duration,
    ) {
        let _ = (buf, area, character_area, mood, audio, now);
    }

    fn picker(&self, kind: Kind) -> &Picker {
        match kind {
            Kind::Character => &self.character,
            Kind::Scene => &self.scene,
        }
    }
}
