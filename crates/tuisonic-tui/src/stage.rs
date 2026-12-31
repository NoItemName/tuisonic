//! What is on stage, and the choice made in the gallery.

use std::{path::Path, time::Duration};

use ratatui::{buffer::Buffer, layout::Rect};
use tuisonic_app::{Gallery, Motion};
use tuisonic_art::{Animation, Audio, Kind, Mood, Song, Stage};
use tuisonic_domain::{Lang, PlayState, PlayerStatus};

use crate::picture::Pictures;

/// Gallery tabs, in order.
pub(crate) const KINDS: [Kind; 2] = [Kind::Character, Kind::Scene];

/// The stage plus what drives it.
pub(crate) struct Scenery {
    stage: Stage,
    /// Time since the interface started; drives the animations.
    pub(crate) time: Duration,
    /// What the character is doing.
    pub(crate) mood: Mood,
    /// What the music is doing.
    pub(crate) audio: Audio,
    /// Pinned names from before the gallery opened; `None` means random.
    saved: Option<[Option<String>; 2]>,
    previewed: Option<(usize, usize)>,
    /// Remembered names whose art is not there now, maybe for a while.
    missing: [Option<String>; 2],
    /// Draws real pictures, where the terminal can show them.
    pub(crate) pictures: Option<Pictures>,
}

impl Scenery {
    /// Loads the library, with the art in `personal` added to it; returns it
    /// with its warnings.
    pub(crate) fn load(personal: Option<&Path>, lang: Lang) -> (Self, Vec<String>) {
        let (stage, warnings) = Stage::load(personal, lang);
        let scenery = Self {
            stage,
            time: Duration::ZERO,
            mood: Mood::Idle,
            audio: Audio::default(),
            saved: None,
            previewed: None,
            missing: [None, None],
            pictures: None,
        };
        (scenery, warnings)
    }

    /// Draws the scene over `area` and the character inside `character`.
    pub(crate) fn render(&mut self, buf: &mut Buffer, area: Rect, character: Rect) {
        let (mood, audio, now) = (self.mood, &self.audio, self.time);
        match &mut self.pictures {
            Some(pictures) if pictures.takes(area) => {
                let cell = pictures.cell;
                let picture = self.stage.compose(area, character, cell, mood, audio, now);
                pictures.draw(buf, area, &picture, now);
            }
            _ => self.stage.render(buf, area, character, mood, audio, now),
        }
    }

    /// Sets how much the stage moves.
    pub(crate) fn animate(&mut self, motion: Motion) {
        self.stage.set_animation(match motion {
            Motion::Full => Animation::Full,
            Motion::Reduced => Animation::Reduced,
            Motion::Off => Animation::Off,
        });
    }

    /// Dances to what the player says it plays.
    pub(crate) fn follow(&mut self, status: &PlayerStatus) {
        self.stage.follow(status.token.map(|entry| Song {
            entry,
            position: status.position,
            playing: status.state == PlayState::Playing,
        }));
    }

    /// Picks other random art.
    pub(crate) fn shuffle(&mut self) {
        self.stage.shuffle();
    }

    /// Titles of one kind, marking the user's own.
    pub(crate) fn titles(&self, kind: Kind) -> Vec<String> {
        self.of(kind)
            .map(|e| {
                if e.personal {
                    format!("{} ★", e.title)
                } else {
                    e.title.clone()
                }
            })
            .collect()
    }

    /// Names of the scenes, in the order of the gallery.
    pub(crate) fn scene_names(&self) -> Vec<String> {
        self.of(Kind::Scene).map(|e| e.name.clone()).collect()
    }

    /// Name of the scene drawn now; `None` while a preview is open, since it
    /// is not a choice yet, or when the scene is not in the library.
    pub(crate) fn scene_shown(&self) -> Option<String> {
        if self.saved.is_some() {
            return None;
        }
        let name = self.stage.current(Kind::Scene)?;
        self.of(Kind::Scene)
            .any(|e| e.name == name)
            .then(|| name.to_owned())
    }

    fn of(&self, kind: Kind) -> impl Iterator<Item = &tuisonic_art::Entry> {
        self.stage.entries().iter().filter(move |e| e.kind == kind)
    }

    /// Gallery row of the pinned art of one kind; 0 is "at random".
    fn pinned_row(&self, tab: usize) -> usize {
        let pinned = self.pinned();
        let at = self
            .of(KINDS[tab])
            .position(|e| Some(&e.name) == pinned[tab].as_ref());
        at.map_or(0, |i| i + 1)
    }

    /// Title of the pinned art of one kind; `None` means random.
    pub(crate) fn pinned_title(&self, tab: usize) -> Option<String> {
        let row = self.pinned_row(tab.min(1)).checked_sub(1)?;
        self.titles(KINDS[tab.min(1)]).into_iter().nth(row)
    }

    /// Pins the next art of one kind, going through "at random".
    pub(crate) fn cycle(&mut self, tab: usize) {
        let tab = tab.min(1);
        let rows = self.of(KINDS[tab]).count() + 1;
        self.confirm(tab, (self.pinned_row(tab) + 1) % rows);
    }

    /// Row 0 is "at random".
    fn select(&mut self, tab: usize, index: usize) {
        let kind = KINDS[tab.min(1)];
        let name = index
            .checked_sub(1)
            .and_then(|i| self.of(kind).nth(i))
            .map(|e| e.name.clone());
        self.stage.select(kind, name.as_deref());
    }

    fn restore(&mut self, tab: usize) {
        if let Some(saved) = &self.saved {
            self.stage.select(KINDS[tab], saved[tab].as_deref());
        }
    }

    /// Names pinned for good, not counting a preview; `None` means random.
    pub(crate) fn pinned(&self) -> [Option<String>; 2] {
        if let Some(saved) = &self.saved {
            return saved.clone();
        }
        KINDS.map(|k| {
            (!self.stage.is_random(k)).then(|| self.stage.current(k).map(str::to_string))?
        })
    }

    /// Pins remembered names; unknown ones stay random but are not forgotten.
    pub(crate) fn pin(&mut self, names: [Option<&str>; 2]) {
        for (tab, name) in names.into_iter().enumerate() {
            if name.is_some() {
                self.stage.select(KINDS[tab], name);
                if self.stage.is_random(KINDS[tab]) {
                    self.missing[tab] = name.map(str::to_string);
                }
            }
        }
    }

    /// Names to remember: the pinned ones, or those whose art is missing.
    pub(crate) fn chosen(&self) -> [Option<String>; 2] {
        let [character, scene] = self.pinned();
        let [no_character, no_scene] = self.missing.clone();
        [character.or(no_character), scene.or(no_scene)]
    }

    /// Follows the gallery: opening, previewing the cursor and cancelling.
    pub(crate) fn sync(&mut self, gallery: Option<&mut Gallery>) {
        let Some(gallery) = gallery else {
            self.restore(0);
            self.restore(1);
            self.saved = None;
            return;
        };
        if self.saved.is_none() {
            let pinned = self.pinned();
            for (tab, kind) in KINDS.into_iter().enumerate() {
                gallery.len[tab] = self.of(kind).count() + 1;
                let at = self
                    .of(kind)
                    .position(|e| Some(&e.name) == pinned[tab].as_ref());
                gallery.cursor[tab] = at.map_or(0, |i| i + 1);
            }
            self.saved = Some(pinned);
            self.previewed = Some((gallery.tab, gallery.cursor[gallery.tab]));
            return;
        }
        let at = (gallery.tab, gallery.cursor[gallery.tab]);
        if self.previewed != Some(at) {
            self.previewed = Some(at);
            self.restore(1 - at.0.min(1));
            self.select(at.0, at.1);
        }
    }

    /// Keeps the chosen row and undoes the preview of the other kind.
    pub(crate) fn confirm(&mut self, tab: usize, index: usize) {
        self.restore(1 - tab.min(1));
        self.select(tab, index);
        self.missing[tab.min(1)] = None;
        self.saved = None;
    }
}
