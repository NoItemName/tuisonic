//! Pixel art library: hand-drawn characters and scenes that follow the music.
//! The file format is documented in `docs/SPRITES.md`.

use std::path::Path;
use std::time::Duration;

use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use rusonic_cli_domain::Lang;

mod canvas;
mod draw;
mod effects;
mod library;
mod motion;
mod random;
mod scale;

use canvas::Canvas;
use draw::{Bounds, Figures, Placement};
use effects::Sky;
use library::{Library, Scene};
use motion::Motion;
use random::{Picker, Rng};
use scale::Cache;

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

/// How much the stage moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Animation {
    /// Everything.
    #[default]
    Full,
    /// No lightning or beat reactions, slow effects, 8 frames per second.
    Reduced,
    /// A still picture.
    Off,
}

/// The library plus whatever is on stage now.
#[derive(Debug, Default)]
pub struct Stage {
    entries: Vec<Entry>,
    library: Library,
    rng: Rng,
    character: Picker,
    scene: Picker,
    motion: Motion,
    canvas: Canvas,
    animation: Animation,
    /// Scenes resized for the canvases on screen, keyed by name and size.
    scenes: Cache<(String, u32, u32), Scene>,
    figures: Figures,
}

impl Stage {
    /// Loads the built-in library and, when given, the personal folder holding
    /// `sprites/` and `scenes/`. Invalid files are skipped and described in the
    /// returned warnings. Warnings and built-in titles are in `lang`.
    pub fn load(personal: Option<&Path>, lang: Lang) -> (Self, Vec<String>) {
        let mut library = Library::load(personal, lang);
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

    /// Sets how much the stage moves.
    pub fn set_animation(&mut self, animation: Animation) {
        self.animation = animation;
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
        let still = Audio::default();
        let (audio, now) = match self.animation {
            Animation::Full => (audio, now),
            // Time advances in steps, however often the screen is drawn.
            Animation::Reduced => (
                &still,
                Duration::from_millis(now.as_millis() as u64 / 125 * 125),
            ),
            Animation::Off => (&still, Duration::ZERO),
        };
        self.motion.update(audio, now);
        self.motion.calm = self.animation != Animation::Full;
        let visible = area.intersection(buf.area);
        if visible.is_empty() {
            return;
        }
        let canvas = &mut self.canvas;
        canvas.reset(i32::from(area.width), i32::from(area.height) * 2);

        let scene = self
            .scene
            .current
            .as_ref()
            .and_then(|name| Some((name, self.library.scenes.get(name)?)));
        let art = self
            .character
            .current
            .as_ref()
            .and_then(|name| Some((name, self.library.characters.get(name)?)));
        // The scale of the scene, resized height over full height, which the
        // character shares.
        let mut scale = (1, 1);
        let mut full_width = 0;
        let stage = scene.map(|(name, full)| {
            let size = (full.background.width, full.background.height);
            let (width, height) = draw::scene_size(size, canvas);
            scale = (height, size.1);
            full_width = size.0;
            let scene = self.scenes.get(
                |k| k.0 == *name && (k.1, k.2) == (width, height),
                || ((name.clone(), width, height), full.resized(width, height)),
            );
            Sky {
                scene,
                place: Placement::new(scene, canvas),
                motion: &self.motion,
            }
        });
        if let Some(sky) = &stage {
            sky.place
                .backdrop(canvas, sky.scene, full_width, &self.motion);
            sky.behind(canvas);
        }

        // A scene without ground has no room for a character nobody asked for.
        let welcome = scene.is_none_or(|(_, s)| s.ground.is_some()) || self.character.pinned;
        if let Some((name, art)) = art.filter(|_| welcome) {
            let inner = character_area.intersection(area);
            let left = i32::from(inner.x.saturating_sub(area.x));
            let top = i32::from(inner.y.saturating_sub(area.y)) * 2;
            let bounds = Bounds {
                left,
                top,
                right: left + i32::from(inner.width),
                bottom: top + i32::from(inner.height) * 2,
            };
            let ground = stage.as_ref().and_then(|s| s.place.ground(s.scene));
            draw::character(
                canvas,
                &mut self.figures,
                (name, art),
                bounds,
                ground,
                scale,
                mood,
                &self.motion,
            );
        }

        if let Some(sky) = &stage {
            sky.in_front(canvas);
            sky.place.foreground(canvas, sky.scene, self.motion.now);
        }
        canvas.flush(buf, area);
    }

    fn picker(&self, kind: Kind) -> &Picker {
        match kind {
            Kind::Character => &self.character,
            Kind::Scene => &self.scene,
        }
    }
}

/// What `check` found in a folder of personal art.
#[derive(Debug, Default)]
pub struct Check {
    /// The characters and scenes that loaded.
    pub entries: Vec<Entry>,
    /// One line per file that was skipped or is invalid.
    pub warnings: Vec<String>,
}

/// Validates the personal art in `root`, a folder holding `sprites/` and
/// `scenes/`. The built-in art is not read.
pub fn check(root: &Path, lang: Lang) -> Check {
    let mut library = Library::check(root, lang);
    let warnings = std::mem::take(&mut library.warnings);
    Check {
        entries: library.entries(),
        warnings,
    }
}

/// The first frame of the item called `name`, drawn `size` cells big as text
/// with colours. A character wins over a scene with the same name. The other
/// kind stays on its first item, so the output does not change between runs.
/// `None` if there is no item with that name.
pub fn preview(stage: &mut Stage, name: &str, (width, height): (u16, u16)) -> Option<String> {
    let kind = [Kind::Character, Kind::Scene].into_iter().find(|&kind| {
        stage
            .entries()
            .iter()
            .any(|e| e.kind == kind && e.name == name)
    })?;
    let other = match kind {
        Kind::Character => Kind::Scene,
        Kind::Scene => Kind::Character,
    };
    let first = stage
        .entries()
        .iter()
        .find(|e| e.kind == other)
        .map(|e| e.name.clone());
    stage.select(kind, Some(name));
    stage.select(other, first.as_deref());
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    stage.render(
        &mut buf,
        area,
        area,
        Mood::Idle,
        &Audio::default(),
        Duration::ZERO,
    );
    Some(ansi(&buf))
}

/// `buf` as terminal text: one line per row, each cell a character with its
/// colours as escape codes. Colours that are not RGB use the terminal's own.
pub fn ansi(buf: &Buffer) -> String {
    let mut text = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            let Some(cell) = buf.cell((x, y)) else {
                continue;
            };
            push_colour(&mut text, 38, cell.fg);
            push_colour(&mut text, 48, cell.bg);
            text.push_str(cell.symbol());
        }
        text.push_str("\x1b[0m\n");
    }
    text
}

/// Escape code for a foreground (`38`) or background (`48`) colour.
fn push_colour(text: &mut String, layer: u8, colour: Color) {
    let code = match colour {
        Color::Rgb(r, g, b) => format!("{layer};2;{r};{g};{b}"),
        // 39 and 49 are the terminal's default colours.
        _ => (layer + 1).to_string(),
    };
    text.push_str(&format!("\x1b[{code}m"));
}

#[cfg(test)]
mod tests;
