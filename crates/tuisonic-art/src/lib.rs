//! Pixel art library: hand-drawn characters and scenes that follow the music.
//! The file format is documented in `docs/SPRITES.md`.

use std::path::Path;
use std::time::Duration;

use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use tuisonic_domain::Lang;

mod canvas;
mod choreo;
mod clock;
mod draw;
mod effects;
mod library;
mod motion;
mod random;
mod scale;

use canvas::Canvas;
use draw::{Bounds, Figures, Placement};
use effects::Sky;
use library::{Character, Library, Scene};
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
    /// Music is playing and somebody sings.
    Sing,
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

/// The song that plays. The dance goes by the position in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Song {
    /// Tells one entry of the queue from another.
    pub entry: u64,
    /// Position in the song.
    pub position: Duration,
    /// Whether it advances.
    pub playing: bool,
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
    song: Option<Song>,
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

    /// Tells which song plays and where it is; `None` if there is none.
    pub fn follow(&mut self, song: Option<Song>) {
        self.song = song;
    }

    /// Picks other random art right now, without repeating until all were seen.
    /// Pinned kinds do not change.
    pub fn shuffle(&mut self) {
        self.character
            .next(&mut self.rng, self.library.characters.keys());
        self.scene.next(&mut self.rng, self.library.scenes.keys());
    }

    /// Draws the scene over the whole `area` and the character inside
    /// `character_area`, in half blocks. `now` is the time since the program
    /// started; it drives every animation, so the same value draws the same
    /// frame.
    pub fn render(
        &mut self,
        buf: &mut Buffer,
        area: Rect,
        character_area: Rect,
        mood: Mood,
        audio: &Audio,
        now: Duration,
    ) {
        self.advance(audio, now);
        if area.intersection(buf.area).is_empty() {
            return;
        }
        let size = (u32::from(area.width), u32::from(area.height) * 2);
        self.canvas.reset(size.0 as i32, size.1 as i32);
        let scene = self.scene().map(|(_, full)| {
            let full = (full.background.width, full.background.height);
            (draw::scene_size(full, &self.canvas), full)
        });
        // The character shares the scale of the scene.
        let scale = scene.map_or((1, 1), |(size, full)| (size.1, full.1));
        let bounds = bounds(area, character_area, (1, 2), 1);
        self.paint(scene.map(|s| s.0), scale, 1, bounds, mood);
        self.canvas.flush(buf, area);
    }

    /// Draws the same as [`Stage::render`] as a picture for an area whose cells
    /// measure `cell` screen pixels. The art keeps every pixel it has, for the
    /// picture to be enlarged by a whole factor.
    pub fn compose(
        &mut self,
        area: Rect,
        character_area: Rect,
        cell: (u32, u32),
        mood: Mood,
        audio: &Audio,
        now: Duration,
    ) -> Picture<'_> {
        self.advance(audio, now);
        let inner = character_area.intersection(area);
        let pixels = |r: Rect| (u32::from(r.width) * cell.0, u32::from(r.height) * cell.1);
        let size = pixels(area);
        let scene = self.scene().map(|(_, s)| &s.background);
        let scene = scene.map(|b| (b.width, b.height));
        let figure = self.character().and_then(|(_, art)| art.state(Mood::Idle));
        let figure = figure.map(|idle| (idle.width, idle.height));
        let grid = draw::grid(size, pixels(inner), scene, figure);
        let (width, height) = (size.0.div_ceil(grid.pixel), size.1.div_ceil(grid.pixel));
        self.canvas.reset(width as i32, height as i32);
        let unit = match (grid.scene, scene) {
            (Some(on_grid), Some(full)) => (on_grid.0 / full.0).max(1),
            _ => 1,
        };
        let bounds = bounds(area, inner, cell, grid.pixel);
        if width > 0 && height > 0 {
            self.paint(grid.scene, (1, 1), unit as i32, bounds, mood);
        }
        Picture {
            width,
            height,
            scale: grid.pixel,
            pixels: self.canvas.pixels(),
        }
    }

    /// Moves the animations on to `now`.
    fn advance(&mut self, audio: &Audio, now: Duration) {
        let still = Audio::default();
        // Time advances in steps, however often the screen is drawn.
        let step = |t: Duration| Duration::from_millis(t.as_millis() as u64 / 125 * 125);
        let (audio, song, now) = match self.animation {
            Animation::Full => (audio, self.song, now),
            Animation::Reduced => {
                let song = self.song.map(|song| Song {
                    position: step(song.position),
                    ..song
                });
                (&still, song, step(now))
            }
            Animation::Off => (&still, None, Duration::ZERO),
        };
        self.motion.update(audio, song, now);
        self.motion.calm = self.animation != Animation::Full;
    }

    /// The scene on stage.
    fn scene(&self) -> Option<(&String, &Scene)> {
        let name = self.scene.current.as_ref()?;
        Some((name, self.library.scenes.get(name)?))
    }

    /// The character on stage. A scene without ground has no room for one
    /// nobody asked for.
    fn character(&self) -> Option<(&String, &Character)> {
        let ground = self.scene().is_none_or(|(_, s)| s.ground.is_some());
        let name = self.character.current.as_ref()?;
        let art = self.library.characters.get(name)?;
        (ground || self.character.pinned).then_some((name, art))
    }

    /// Paints the canvas: the scene resized to `size`, with effects in blocks
    /// of `unit` pixels, and the character inside `bounds`.
    fn paint(
        &mut self,
        size: Option<(u32, u32)>,
        scale: (u32, u32),
        unit: i32,
        bounds: Bounds,
        mood: Mood,
    ) {
        // Taken out so that the caches can change while the library is read.
        let mut canvas = std::mem::take(&mut self.canvas);
        let mut scenes = std::mem::take(&mut self.scenes);
        let mut figures = std::mem::take(&mut self.figures);
        let mut full_width = 0;
        let stage = self.scene().zip(size).map(|((name, full), (w, h))| {
            full_width = full.background.width;
            let scene = scenes.get(
                |k| k.0 == *name && (k.1, k.2) == (w, h),
                || ((name.clone(), w, h), full.resized(w, h)),
            );
            Sky {
                scene,
                place: Placement::new(scene, &canvas),
                motion: &self.motion,
                unit,
            }
        });
        if let Some(sky) = &stage {
            sky.place
                .backdrop(&mut canvas, sky.scene, full_width, &self.motion);
            sky.behind(&mut canvas);
        }
        if let Some((name, art)) = self.character() {
            let ground = stage.as_ref().and_then(|s| s.place.ground(s.scene));
            draw::character(
                &mut canvas,
                &mut figures,
                (name, art),
                bounds,
                ground,
                scale,
                mood,
                &self.motion,
            );
        }
        if let Some(sky) = &stage {
            sky.in_front(&mut canvas);
            sky.place
                .foreground(&mut canvas, sky.scene, self.motion.now);
        }
        self.canvas = canvas;
        self.scenes = scenes;
        self.figures = figures;
    }

    fn picker(&self, kind: Kind) -> &Picker {
        match kind {
            Kind::Character => &self.character,
            Kind::Scene => &self.scene,
        }
    }
}

/// The stage as pixels, to be shown enlarged `scale` times and cut to the area.
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Side of each pixel on the screen, in screen pixels.
    pub scale: u32,
    /// The pixels, row by row. Alpha is 0 where nothing is drawn.
    pub pixels: &'a [[u8; 4]],
}

/// Where `inner` falls on a canvas over `area`, whose cells measure `cell`
/// units and whose pixels measure `pixel` of them.
fn bounds(area: Rect, inner: Rect, cell: (u32, u32), pixel: u32) -> Bounds {
    let inner = inner.intersection(area);
    let on = |cells: u16, side: u32| (u32::from(cells) * side / pixel) as i32;
    let (left, top) = (
        inner.x.saturating_sub(area.x),
        inner.y.saturating_sub(area.y),
    );
    Bounds {
        left: on(left, cell.0),
        top: on(top, cell.1),
        right: on(left + inner.width, cell.0),
        bottom: on(top + inner.height, cell.1),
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
