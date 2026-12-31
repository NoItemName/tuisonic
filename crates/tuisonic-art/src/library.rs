//! Loading and validation of built-in and personal art.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::{ImageFormat, ImageReader};
use serde::Deserialize;
use tuisonic_domain::{
    Lang, Text, bad_colour, bad_move_beats, bad_move_name, bad_toml, builtin_title, frame_too_wide,
    missing_move, odd_height, size_out_of_range, too_many_frames, width_not_multiple,
};

use crate::choreo::{Choreo, MAX_MOVES};
use crate::{Entry, Kind, Mood, scale};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/builtin.rs"));
}

const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_FRAMES: u32 = 32;
/// Largest frame of a character and of a scene.
const MAX_FIGURE: (u32, u32) = (256, 256);
const MAX_SCENE: (u32, u32) = (640, 360);
/// Pixels of a whole strip, 8 MiB in memory: 32 frames of the largest
/// character, or 9 of the largest scene.
const MAX_STRIP: u64 = 1 << 21;
/// Pixels of all the moves of a character, 16 MiB in memory.
const MAX_MOVES_PIXELS: usize = 1 << 22;
/// Longest move, in beats.
const MAX_BEATS: u32 = 64;
const STATES: [(&str, Mood); 7] = [
    ("idle", Mood::Idle),
    ("dance", Mood::Dance),
    ("sing", Mood::Sing),
    ("sleep", Mood::Sleep),
    ("offline", Mood::Offline),
    ("search", Mood::Search),
    ("happy", Mood::Happy),
];

/// An animation strip held in memory.
#[derive(Debug)]
pub(crate) struct Anim {
    /// Frame width.
    pub(crate) width: u32,
    /// Frame height.
    pub(crate) height: u32,
    pub(crate) frames: u32,
    pub(crate) fps: f32,
    pub(crate) beats: u32,
    /// The whole strip, row by row. Shared by the enlarged copies.
    pixels: Arc<Vec<[u8; 4]>>,
    /// Side of the block each stored pixel shows as.
    zoom: u32,
}

impl Anim {
    /// Pixel of one frame; coordinates must be inside the frame.
    pub(crate) fn pixel(&self, frame: u32, x: u32, y: u32) -> [u8; 4] {
        let width = self.width / self.zoom;
        let stride = (width * self.frames) as usize;
        let (x, y) = (x / self.zoom, y / self.zoom);
        let index = y as usize * stride + (frame % self.frames * width + x) as usize;
        self.pixels.get(index).copied().unwrap_or_default()
    }

    /// A copy where every pixel is a `k` × `k` block. It takes no memory.
    fn enlarged(&self, k: u32) -> Anim {
        Anim {
            width: self.width * k,
            height: self.height * k,
            pixels: Arc::clone(&self.pixels),
            zoom: self.zoom * k,
            ..*self
        }
    }

    /// A copy with every frame resized to `width` × `height`, mixing colours.
    pub(crate) fn resized(&self, width: u32, height: u32) -> Anim {
        self.resampled(width, height, false)
    }

    /// A copy resized without mixing colours, for figures. A whole multiple of
    /// the size keeps every pixel as an exact block; anything else takes the
    /// dominant colour of each area.
    pub(crate) fn resized_sharp(&self, width: u32, height: u32) -> Anim {
        self.resampled(width, height, true)
    }

    fn resampled(&self, width: u32, height: u32, sharp: bool) -> Anim {
        let (from, to) = ((self.width, self.height), (width, height));
        if let Some(k) = scale::integer_factor(from, to) {
            return self.enlarged(k);
        }
        let mut pixels = Vec::with_capacity((width * self.frames * height) as usize);
        for y in 0..height {
            for frame in 0..self.frames {
                for x in 0..width {
                    let source = |sx, sy| self.pixel(frame, sx, sy);
                    pixels.push(if sharp {
                        scale::sample_sharp((x, y), from, to, source)
                    } else {
                        scale::sample((x, y), from, to, source)
                    });
                }
            }
        }
        Anim {
            width,
            height,
            pixels: Arc::new(pixels),
            zoom: 1,
            ..*self
        }
    }

    /// Frame shown at `seconds` when running on its own clock.
    pub(crate) fn frame_at(&self, seconds: f64) -> u32 {
        (seconds * f64::from(self.fps)) as u64 as u32 % self.frames
    }

    /// Frame shown at `beat` when the strip lasts its `beats`.
    pub(crate) fn frame_on(&self, beat: f64) -> u32 {
        let beats = f64::from(self.beats);
        let frame = beat.rem_euclid(beats) / beats * f64::from(self.frames);
        (frame as u32).min(self.frames - 1)
    }
}

/// Procedural effect asked by a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Effect {
    Rain,
    Storm,
    Snow,
    Stars,
    Fireflies,
    Fog,
    Embers,
}

/// How the lights layer follows the music.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum React {
    Beat,
    Bass,
    Flicker,
    #[default]
    Steady,
}

#[derive(Debug)]
pub(crate) struct Character {
    states: BTreeMap<&'static str, Anim>,
    /// Danced instead of the dance strip.
    pub(crate) choreo: Option<Choreo>,
}

impl Character {
    pub(crate) fn state(&self, mood: Mood) -> Option<&Anim> {
        let (name, _) = STATES.iter().find(|(_, m)| *m == mood)?;
        self.states.get(name)
    }
}

#[derive(Debug)]
pub(crate) struct Scene {
    pub(crate) background: Anim,
    pub(crate) lights: Option<Anim>,
    pub(crate) foreground: Option<Anim>,
    pub(crate) react: React,
    pub(crate) effects: Vec<Effect>,
    pub(crate) sky: [u8; 3],
    pub(crate) ground: Option<u32>,
    /// Background pixels that belong to the sky, where stars may show.
    pub(crate) open_sky: Arc<Vec<bool>>,
}

impl Scene {
    /// Whether a background pixel belongs to the sky.
    pub(crate) fn is_open(&self, x: u32, y: u32) -> bool {
        let zoom = self.background.zoom;
        let index = y / zoom * (self.background.width / zoom) + x / zoom;
        self.open_sky.get(index as usize).copied().unwrap_or(false)
    }

    /// A copy with every layer, the ground and the sky mask resized so that the
    /// background measures `width` × `height`.
    pub(crate) fn resized(&self, width: u32, height: u32) -> Scene {
        let from = (self.background.width, self.background.height);
        let layer = |anim: &Anim| {
            // Layers follow the background's factor, whatever their size.
            let w = (anim.width * width).div_ceil(from.0.max(1)).max(1);
            let h = (anim.height * height).div_ceil(from.1.max(1)).max(1);
            anim.resized(w, h)
        };
        let sky = |x: u32, y: u32| {
            // Opaque means sky, so the majority of the area decides.
            if self.is_open(x, y) {
                [0, 0, 0, 255]
            } else {
                [0; 4]
            }
        };
        let open_sky = if scale::integer_factor(from, (width, height)).is_some() {
            Arc::clone(&self.open_sky)
        } else {
            let mask = (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|at| scale::sample(at, from, (width, height), sky)[3] > 0);
            Arc::new(mask.collect())
        };
        Scene {
            background: self.background.resized(width, height),
            lights: self.lights.as_ref().map(layer),
            foreground: self.foreground.as_ref().map(layer),
            react: self.react,
            effects: self.effects.clone(),
            sky: self.sky,
            ground: self.ground.map(|g| g * height / from.1.max(1)),
            open_sky,
        }
    }
}

/// Everything that could be loaded.
#[derive(Debug, Default)]
pub(crate) struct Library {
    pub(crate) characters: BTreeMap<String, Character>,
    pub(crate) scenes: BTreeMap<String, Scene>,
    entries: BTreeMap<(bool, String), Entry>,
    pub(crate) warnings: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Timing {
    fps: Option<f32>,
    beats: Option<u32>,
}

/// A move of a choreography; its strip is `move-<name>.png`.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MoveToml {
    beats: u32,
}

impl Default for MoveToml {
    fn default() -> Self {
        Self { beats: 1 }
    }
}

/// The routine danced with any song. Unknown keys are errors, which leaves
/// room for routines of single songs.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ChoreoToml {
    steps: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SpriteToml {
    name: Option<String>,
    #[serde(rename = "author")]
    _author: Option<String>,
    #[serde(rename = "license")]
    _license: Option<String>,
    tags: Vec<String>,
    frame_width: Option<u32>,
    idle: Timing,
    dance: Timing,
    sing: Timing,
    sleep: Timing,
    offline: Timing,
    search: Timing,
    happy: Timing,
    moves: BTreeMap<String, MoveToml>,
    choreo: Option<ChoreoToml>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Background {
    frame_width: Option<u32>,
    fps: Option<f32>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Lights {
    react: React,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SceneToml {
    name: Option<String>,
    #[serde(rename = "author")]
    _author: Option<String>,
    #[serde(rename = "license")]
    _license: Option<String>,
    tags: Vec<String>,
    effects: Vec<Effect>,
    sky: Option<String>,
    ground: Option<u32>,
    lights: Lights,
    background: Background,
}

enum Data {
    Embedded(&'static [u8]),
    Disk(PathBuf),
}

impl Data {
    fn read(&self, lang: Lang) -> Result<Vec<u8>, String> {
        let path = match self {
            Self::Embedded(bytes) => return Ok(bytes.to_vec()),
            Self::Disk(path) => path,
        };
        let failed = |_| Text::CannotRead.get(lang).to_owned();
        // Checked before opening so that a pipe cannot block the program.
        if !fs::metadata(path).map_err(failed)?.is_file() {
            return Err(Text::NotAFile.get(lang).to_owned());
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(failed)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(failed)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Text::TooBig.get(lang).to_owned());
        }
        Ok(bytes)
    }
}

/// The files of one item, by file name.
struct Source {
    files: BTreeMap<String, Data>,
    /// A lone PNG rather than a folder.
    single: bool,
    /// Where it is, for warnings.
    path: String,
    /// Language of the warnings.
    lang: Lang,
}

/// A problem with one file of an item; empty means the item itself.
struct Problem(String, String);

type Loaded<T> = Result<T, Problem>;

/// Width, height and pixels of a decoded PNG.
type Decoded = (u32, u32, Vec<[u8; 4]>);

impl Source {
    fn png(&self, file: &str, max: (u32, u32)) -> Loaded<Option<Decoded>> {
        let Some(data) = self.files.get(file) else {
            return Ok(None);
        };
        decode(data, max, self.lang)
            .map(Some)
            .map_err(|why| Problem(file.to_owned(), why))
    }

    fn toml<T: Default + for<'de> Deserialize<'de>>(&self, file: &str) -> Loaded<T> {
        let Some(data) = self.files.get(file) else {
            return Ok(T::default());
        };
        let problem = |why: String| Problem(file.to_owned(), why);
        let text = String::from_utf8(data.read(self.lang).map_err(problem)?)
            .map_err(|_| problem(Text::NotUtf8.get(self.lang).to_owned()))?;
        toml::from_str(&text).map_err(|e| {
            let line = e.span().map_or(1, |s| {
                text.get(..s.start)
                    .map_or(1, |t| t.matches('\n').count() + 1)
            });
            let why = e
                .message()
                .split(", expected")
                .next()
                .unwrap_or_default()
                .replace("unknown field", Text::UnknownField.get(self.lang))
                .replace("unknown variant", Text::UnknownVariant.get(self.lang));
            problem(bad_toml(self.lang, line, &why))
        })
    }

    fn describe(&self, Problem(file, why): Problem) -> String {
        if self.single || file.is_empty() {
            format!("{}: {why}", self.path)
        } else {
            format!("{}/{file}: {why}", self.path)
        }
    }
}

fn decode(data: &Data, (max_w, max_h): (u32, u32), lang: Lang) -> Result<Decoded, String> {
    let bytes = data.read(lang)?;
    let reader = || ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Png);
    let broken = |_| Text::BadPng.get(lang).to_owned();
    // Dimensions come from the header, before any large allocation.
    let (w, h) = reader().into_dimensions().map_err(broken)?;
    let pixels = u64::from(w) * u64::from(h);
    if w == 0 || h == 0 || w > max_w * MAX_FRAMES || h > max_h || pixels > MAX_STRIP {
        return Err(size_out_of_range(lang, w, h));
    }
    if h % 2 != 0 {
        return Err(odd_height(lang, h));
    }
    let image = reader().decode().map_err(broken)?.into_rgba8();
    let pixels = image
        .pixels()
        .map(|p| {
            let [r, g, b, a] = p.0;
            if a < 128 { [0; 4] } else { [r, g, b, 255] }
        })
        .collect();
    Ok((w, h, pixels))
}

fn anim(
    file: &str,
    (w, h, pixels): Decoded,
    frame_width: u32,
    max_width: u32,
    timing: &Timing,
    lang: Lang,
) -> Loaded<Anim> {
    let problem = |why: String| Problem(file.to_owned(), why);
    if frame_width == 0 || w % frame_width != 0 {
        return Err(problem(width_not_multiple(lang, w, frame_width)));
    }
    if frame_width > max_width {
        return Err(problem(frame_too_wide(lang, frame_width, h, max_width)));
    }
    let frames = w / frame_width;
    if frames > MAX_FRAMES {
        return Err(problem(too_many_frames(lang, frames)));
    }
    let fps = timing.fps.unwrap_or(4.0);
    Ok(Anim {
        width: frame_width,
        height: h,
        frames,
        fps: if fps.is_finite() {
            fps.clamp(0.0, 60.0)
        } else {
            4.0
        },
        beats: timing.beats.unwrap_or(1).clamp(1, MAX_BEATS),
        pixels: Arc::new(pixels),
        zoom: 1,
    })
}

/// Loads a character. A state file that does not load is skipped with a
/// warning; idle is required, so without it the whole character fails.
fn character(
    source: &Source,
    warnings: &mut Vec<String>,
) -> Loaded<(Character, Option<String>, Vec<String>)> {
    let meta: SpriteToml = source.toml("sprite.toml")?;
    let timings = [
        &meta.idle,
        &meta.dance,
        &meta.sing,
        &meta.sleep,
        &meta.offline,
        &meta.search,
        &meta.happy,
    ];
    let mut states: BTreeMap<&'static str, Anim> = BTreeMap::new();
    for ((state, _), timing) in STATES.iter().zip(timings) {
        let file = format!("{state}.png");
        let idle = states.get("idle");
        match strip(source, &file, meta.frame_width, timing, idle) {
            Ok(None) => {}
            Ok(Some(anim)) => {
                states.insert(state, anim);
            }
            Err(problem) if *state == "idle" => return Err(problem),
            Err(problem) => warnings.push(source.describe(problem)),
        }
    }
    let Some(idle) = states.get("idle") else {
        return Err(Problem(
            String::new(),
            Text::MissingIdle.get(source.lang).into(),
        ));
    };
    for file in source.files.keys() {
        let name = move_name(file);
        if name.is_some_and(|name| !meta.moves.contains_key(name)) {
            let why = Text::MoveNotListed.get(source.lang).into();
            warnings.push(source.describe(Problem(file.clone(), why)));
        }
    }
    let choreo = choreo(source, &meta, idle).unwrap_or_else(|problem| {
        warnings.push(source.describe(problem));
        None
    });
    Ok((Character { states, choreo }, meta.name, meta.tags))
}

/// One strip of a character, whose frames measure the same as those of `idle`;
/// `None` if there is no such file.
fn strip(
    source: &Source,
    file: &str,
    frame_width: Option<u32>,
    timing: &Timing,
    idle: Option<&Anim>,
) -> Loaded<Option<Anim>> {
    let Some(png) = source.png(file, MAX_FIGURE)? else {
        return Ok(None);
    };
    let (w, h) = (png.0, png.1);
    let guess = if w % h == 0 { h } else { w };
    let frame = frame_width.unwrap_or(guess);
    let anim = anim(file, png, frame, MAX_FIGURE.0, timing, source.lang)?;
    if idle.is_some_and(|idle| (idle.width, idle.height) != (anim.width, anim.height)) {
        let why = Text::FrameNotAsIdle.get(source.lang).into();
        return Err(Problem(file.into(), why));
    }
    Ok(Some(anim))
}

/// The move whose strip is in `file`.
fn move_name(file: &str) -> Option<&str> {
    file.strip_prefix("move-")?.strip_suffix(".png")
}

/// The choreography of a character, if it has one. Any mistake leaves it out
/// whole: a routine with holes would be worse than the plain dance.
fn choreo(source: &Source, meta: &SpriteToml, idle: &Anim) -> Loaded<Option<Choreo>> {
    let lang = source.lang;
    let problem = |why: String| Problem("sprite.toml".into(), why);
    let Some(routine) = &meta.choreo else {
        return if meta.moves.is_empty() {
            Ok(None)
        } else {
            Err(problem(Text::MovesUnused.get(lang).into()))
        };
    };
    if meta.moves.len() > MAX_MOVES {
        return Err(problem(Text::TooManyMoves.get(lang).into()));
    }
    let mut moves = Vec::new();
    let mut pixels = 0;
    for (name, MoveToml { beats }) in &meta.moves {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_';
        if name.is_empty() || !name.bytes().all(plain) {
            return Err(problem(bad_move_name(lang, name)));
        }
        if !(1..=MAX_BEATS).contains(beats) {
            return Err(problem(bad_move_beats(lang, name)));
        }
        let timing = Timing {
            fps: None,
            beats: Some(*beats),
        };
        let file = format!("move-{name}.png");
        let anim = strip(source, &file, meta.frame_width, &timing, Some(idle))?
            .ok_or_else(|| problem(missing_move(lang, name)))?;
        pixels += anim.pixels.len();
        if pixels > MAX_MOVES_PIXELS {
            return Err(problem(Text::MovesTooBig.get(lang).into()));
        }
        moves.push(anim);
    }
    let names: Vec<&String> = meta.moves.keys().collect();
    Choreo::new(&names, moves, &routine.steps, lang)
        .map(Some)
        .map_err(problem)
}

/// Loads a scene. Background is required; a lights or foreground layer that
/// does not load is skipped with a warning.
fn scene(
    source: &Source,
    warnings: &mut Vec<String>,
) -> Loaded<(Scene, Option<String>, Vec<String>)> {
    let meta: SceneToml = source.toml("scene.toml")?;
    let timing = Timing {
        fps: meta.background.fps,
        beats: None,
    };
    let file = "background.png";
    let png = source.png(file, MAX_SCENE)?.ok_or_else(|| {
        Problem(
            String::new(),
            Text::MissingBackground.get(source.lang).into(),
        )
    })?;
    let frame_width = meta.background.frame_width.unwrap_or(png.0);
    let background = anim(file, png, frame_width, MAX_SCENE.0, &timing, source.lang)?;
    let mut layer = |file: &str| -> Option<Anim> {
        let loaded = source.png(file, MAX_SCENE).and_then(|png| {
            let Some(png) = png else {
                return Ok(None);
            };
            let layer = anim(
                file,
                png,
                background.width,
                MAX_SCENE.0,
                &timing,
                source.lang,
            )?;
            if layer.height != background.height {
                return Err(Problem(
                    file.into(),
                    Text::NotAsBackground.get(source.lang).into(),
                ));
            }
            Ok(Some(layer))
        });
        loaded.unwrap_or_else(|problem| {
            warnings.push(source.describe(problem));
            None
        })
    };
    let lights = layer("lights.png");
    let foreground = layer("foreground.png");
    let sky = match &meta.sky {
        Some(text) => parse_colour(text)
            .ok_or_else(|| Problem("scene.toml".into(), bad_colour(source.lang, text)))?,
        None => {
            let [r, g, b, _] = background.pixel(0, 0, 0);
            [r, g, b]
        }
    };
    if meta.ground.is_some_and(|g| g >= background.height) {
        return Err(Problem(
            "scene.toml".into(),
            Text::GroundOutside.get(source.lang).into(),
        ));
    }
    let open_sky = open_sky(&background);
    let scene = Scene {
        background,
        lights,
        foreground,
        react: meta.lights.react,
        effects: meta.effects,
        sky,
        ground: meta.ground,
        open_sky,
    };
    Ok((scene, meta.name, meta.tags))
}

/// Pixels with a sky colour: one found on the top row or on the upper half of
/// either side column.
fn open_sky(image: &Anim) -> Arc<Vec<bool>> {
    let (w, h) = (image.width, image.height);
    let top = (0..w).map(|x| image.pixel(0, x, 0));
    let sides = (0..h / 2).flat_map(|y| [image.pixel(0, 0, y), image.pixel(0, w - 1, y)]);
    let colours: BTreeSet<[u8; 4]> = top.chain(sides).collect();
    let mask = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| colours.contains(&image.pixel(0, x, y)));
    Arc::new(mask.collect())
}

fn parse_colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}

impl Library {
    /// Loads the embedded art and then the personal folder, which overrides it.
    pub(crate) fn load(personal: Option<&Path>, lang: Lang) -> Self {
        let mut library = Self::default();
        for (kind, folder) in [(Kind::Character, "sprites"), (Kind::Scene, "scenes")] {
            library.add_all(kind, embedded_sources(folder, lang), false);
            if let Some(root) = personal {
                let sources = disk_sources(&root.join(folder), kind, &mut library.warnings, lang);
                library.add_all(kind, sources, true);
            }
        }
        library
    }

    /// Loads only the personal folder `root`, to check it. No built-in art.
    pub(crate) fn check(root: &Path, lang: Lang) -> Self {
        let mut library = Self::default();
        for (kind, folder) in [(Kind::Character, "sprites"), (Kind::Scene, "scenes")] {
            let sources = disk_sources(&root.join(folder), kind, &mut library.warnings, lang);
            library.add_all(kind, sources, true);
        }
        library
    }

    /// Entries, characters first, sorted by title.
    pub(crate) fn entries(&self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = self.entries.values().cloned().collect();
        entries.sort_by_cached_key(|e| {
            (
                e.kind == Kind::Scene,
                e.title.to_lowercase(),
                e.name.clone(),
            )
        });
        entries
    }

    fn add_all(&mut self, kind: Kind, sources: Vec<(String, Source)>, personal: bool) {
        for (name, source) in sources {
            let mut warnings = Vec::new();
            let loaded = match kind {
                Kind::Character => character(&source, &mut warnings).map(|(art, title, tags)| {
                    self.characters.insert(name.clone(), art);
                    (title, tags)
                }),
                Kind::Scene => scene(&source, &mut warnings).map(|(art, title, tags)| {
                    self.scenes.insert(name.clone(), art);
                    (title, tags)
                }),
            };
            self.warnings.append(&mut warnings);
            match loaded {
                Ok((title, tags)) => {
                    let entry = Entry {
                        kind,
                        title: (!personal)
                            .then(|| builtin_title(&name, source.lang))
                            .flatten()
                            .map(str::to_owned)
                            .or(title)
                            .unwrap_or_else(|| name.clone()),
                        name: name.clone(),
                        tags,
                        personal,
                    };
                    self.entries.insert((kind == Kind::Scene, name), entry);
                }
                Err(problem) => self.warnings.push(source.describe(problem)),
            }
        }
    }
}

fn single_file(folder: &str) -> &'static str {
    if folder == "sprites" {
        "idle.png"
    } else {
        "background.png"
    }
}

fn embedded_sources(folder: &str, lang: Lang) -> Vec<(String, Source)> {
    let mut sources = BTreeMap::new();
    for &(path, bytes) in embedded::BUILTIN {
        let Some(rest) = path.strip_prefix(folder).and_then(|r| r.strip_prefix('/')) else {
            continue;
        };
        let (name, file, single) = match rest.split_once('/') {
            Some((name, file)) => (name, file, false),
            None => match rest.strip_suffix(".png") {
                Some(name) => (name, single_file(folder), true),
                None => continue,
            },
        };
        let source = sources.entry(name.to_owned()).or_insert_with(|| Source {
            files: BTreeMap::new(),
            single,
            path: format!("{folder}/{name}"),
            lang,
        });
        source.files.insert(file.to_owned(), Data::Embedded(bytes));
    }
    sources.into_iter().collect()
}

/// Sorted paths of a folder; a missing folder is an empty one.
fn list(dir: &Path, warnings: &mut Vec<String>, lang: Lang) -> Vec<PathBuf> {
    match fs::read_dir(dir) {
        Ok(entries) => {
            let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
            paths.sort();
            paths
        }
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                let why = Text::CannotReadFolder.get(lang);
                warnings.push(format!("{}: {why}", dir.display()));
            }
            Vec::new()
        }
    }
}

fn disk_sources(
    dir: &Path,
    kind: Kind,
    warnings: &mut Vec<String>,
    lang: Lang,
) -> Vec<(String, Source)> {
    let folder = if kind == Kind::Scene {
        "scenes"
    } else {
        "sprites"
    };
    let mut sources: BTreeMap<String, Source> = BTreeMap::new();
    for path in list(dir, warnings, lang) {
        let single = !path.is_dir();
        if single && path.extension().is_none_or(|e| e != "png") {
            continue;
        }
        let name = if single {
            path.file_stem()
        } else {
            path.file_name()
        };
        let Some(name) = name.and_then(|n| n.to_str()) else {
            let why = Text::NameNotUtf8.get(lang);
            warnings.push(format!("{}: {why}", path.display()));
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let mut files = BTreeMap::new();
        if single {
            files.insert(single_file(folder).to_owned(), Data::Disk(path.clone()));
        } else {
            for file in list(&path, warnings, lang) {
                if let Some(f) = file.file_name().and_then(|n| n.to_str()) {
                    let known = match kind {
                        Kind::Character => {
                            move_name(f).is_some()
                                || STATES.iter().any(|(s, _)| f == format!("{s}.png"))
                        }
                        Kind::Scene => {
                            ["background.png", "lights.png", "foreground.png"].contains(&f)
                        }
                    };
                    if f.ends_with(".png") && !known {
                        let why = Text::UnknownName.get(lang);
                        warnings.push(format!("{}: {why}", file.display()));
                    }
                    files.insert(f.to_owned(), Data::Disk(file.clone()));
                }
            }
        }
        let source = Source {
            files,
            single,
            path: path.display().to_string(),
            lang,
        };
        // A folder wins over a lone PNG of the same name. The listing is
        // sorted and `name` sorts before `name.png`, so the folder comes first.
        if sources.contains_key(name) {
            let why = Text::RepeatedName.get(lang);
            warnings.push(format!("{}: {why}", path.display()));
            continue;
        }
        sources.insert(name.to_owned(), source);
    }
    sources.into_iter().collect()
}

#[cfg(test)]
mod tests;
