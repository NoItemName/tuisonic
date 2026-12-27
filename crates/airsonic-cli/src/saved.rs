//! What is remembered between sessions, and its form on disk.

use std::ffi::OsString;
use std::path::PathBuf;

use acli_app::{Motion, Repeat, Settings, Viz};
use acli_config::Preferences;
use acli_tui::Memory;

const REPEAT: [(Repeat, &str); 3] = [
    (Repeat::Off, "off"),
    (Repeat::All, "all"),
    (Repeat::One, "one"),
];
const VIZ: [(Viz, &str); 4] = [
    (Viz::Spectrum, "spectrum"),
    (Viz::Mirror, "mirror"),
    (Viz::Scope, "scope"),
    (Viz::Off, "off"),
];
const MOTION: [(Motion, &str); 3] = [
    (Motion::Full, "full"),
    (Motion::Reduced, "reduced"),
    (Motion::Off, "off"),
];

/// The value called `name`, or the default one.
fn named<T: Copy + Default>(table: &[(T, &str)], name: Option<&str>) -> T {
    let found = table.iter().find(|(_, n)| Some(*n) == name);
    found.map_or_else(T::default, |(value, _)| *value)
}

fn name_of<T: PartialEq>(table: &[(T, &str)], value: T) -> Option<String> {
    table
        .iter()
        .find(|(v, _)| *v == value)
        .map(|(_, name)| (*name).to_owned())
}

/// What the interface starts with.
pub(crate) fn settings(saved: Preferences, volume: f32) -> Settings {
    Settings {
        volume: saved
            .volume
            .map_or(volume, |v| f32::from(v.min(100)) / 100.0),
        shuffle: saved.shuffle.unwrap_or(false),
        repeat: named(&REPEAT, saved.repeat.as_deref()),
        hide_sidebar: !saved.library.unwrap_or(true),
        hide_stage: !saved.stage.unwrap_or(true),
        hide_cover: !saved.cover.unwrap_or(true),
        viz: named(&VIZ, saved.visualiser.as_deref()),
        motion: named(&MOTION, saved.animations.as_deref()),
        character: saved.character,
        scene: saved.scene,
    }
}

/// The form written to disk.
pub(crate) fn preferences(settings: &Settings) -> Preferences {
    Preferences {
        volume: Some((settings.volume.clamp(0.0, 1.0) * 100.0).round() as u8),
        shuffle: Some(settings.shuffle),
        repeat: name_of(&REPEAT, settings.repeat),
        library: Some(!settings.hide_sidebar),
        stage: Some(!settings.hide_stage),
        cover: Some(!settings.hide_cover),
        visualiser: name_of(&VIZ, settings.viz),
        animations: name_of(&MOTION, settings.motion),
        character: settings.character.clone(),
        scene: settings.scene.clone(),
    }
}

/// Whether the value of `NO_MOTION` asks for a still interface.
fn no_motion(value: Option<OsString>) -> bool {
    value.is_some_and(|v| !v.is_empty())
}

/// The interface's memory: what was `saved`, and where changes go.
pub(crate) fn memory(
    saved: Preferences,
    volume: f32,
    still: Option<OsString>,
    art: Option<PathBuf>,
    mut store: impl FnMut(Preferences) + 'static,
) -> Memory {
    Memory {
        settings: settings(saved, volume),
        still: no_motion(still),
        art,
        save: Box::new(move |settings| store(preferences(settings))),
    }
}

#[cfg(test)]
mod tests;
