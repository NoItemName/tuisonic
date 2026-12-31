//! What is remembered between sessions, and its form on disk.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use tuisonic_app::{Motion, Repeat, Settings, Viz};
use tuisonic_config::{Config, Preferences};
use tuisonic_domain::{Browse, GainMode, Lang};
use tuisonic_tui::{About, Keymap, Memory};

use crate::error::Result;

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
pub(crate) fn settings(saved: Preferences, config: &Config, volume: f32) -> Settings {
    let browse = config.start_browse(&saved);
    let chosen_browse = saved.browse.as_deref().and_then(Browse::parse);
    let replaygain = config.start_replaygain(&saved);
    let chosen_replaygain = saved.replaygain.as_deref().and_then(GainMode::parse);
    let scrobble = config.start_scrobble(&saved);
    let chosen_scrobble = saved.scrobble;
    Settings {
        browse,
        chosen_browse,
        volume: saved
            .volume
            .map_or(volume, |v| f32::from(v.min(100)) / 100.0),
        shuffle: saved.shuffle.unwrap_or(false),
        repeat: named(&REPEAT, saved.repeat.as_deref()),
        hide_sidebar: !saved.library.unwrap_or(true),
        hide_stage: !saved.stage.unwrap_or(true),
        hide_cover: !saved.cover.unwrap_or(true),
        hide_words: !saved.words.unwrap_or(true),
        viz: named(&VIZ, saved.visualiser.as_deref()),
        motion: named(&MOTION, saved.animations.as_deref()),
        character: saved.character,
        scene: saved.scene,
        hidden_folders: saved.hidden_folders.into_iter().flatten().collect(),
        theme: saved.theme,
        replaygain,
        chosen_replaygain,
        scrobble,
        chosen_scrobble,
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
        words: Some(!settings.hide_words),
        visualiser: name_of(&VIZ, settings.viz),
        animations: name_of(&MOTION, settings.motion),
        character: settings.character.clone(),
        scene: settings.scene.clone(),
        browse: settings.chosen_browse.map(|b| b.name().to_owned()),
        hidden_folders: (!settings.hidden_folders.is_empty())
            .then(|| settings.hidden_folders.iter().cloned().collect()),
        theme: settings.theme.clone(),
        replaygain: settings.chosen_replaygain.map(|m| m.name().to_owned()),
        scrobble: settings.chosen_scrobble,
    }
}

/// Whether the value of `NO_MOTION` asks for a still interface.
fn no_motion(value: Option<OsString>) -> bool {
    value.is_some_and(|v| !v.is_empty())
}

/// What the settings panel shows of the configuration.
fn about(config: &Config) -> About {
    let file = Config::path().ok();
    let home = std::env::home_dir().filter(|h| !h.as_os_str().is_empty());
    let config_file = file.map_or_else(String::new, |file| shorten(&file, home.as_deref()));
    let server = config.resolve_server();
    About {
        config_file,
        server: server.map_or_else(String::new, |s| without_credentials(&s.url)),
    }
}

/// The path with the home directory written as `~`.
fn shorten(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The address without any `user[:password]@` part, which must not be shown.
pub(crate) fn without_credentials(url: &str) -> String {
    let start = url.find("//").map_or(0, |i| i + 2);
    let (scheme, rest) = url.split_at(start);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let from = rest[..end].rfind('@').map_or(0, |i| i + 1);
    format!("{scheme}{}", &rest[from..])
}

/// The interface's memory: what was `saved`, and where changes go.
pub(crate) fn memory(
    saved: Preferences,
    config: &Config,
    volume: f32,
    still: Option<OsString>,
    art: Option<PathBuf>,
    mut store: impl FnMut(Preferences) + 'static,
) -> Memory {
    Memory {
        about: about(config),
        settings: settings(saved, config, volume),
        still: no_motion(still),
        art,
        // Filled in by whoever reads the theme files.
        themes: Vec::new(),
        warnings: Vec::new(),
        keys: Keymap::default(),
        save: Box::new(move |settings| store(preferences(settings))),
        // Filled in once the account is known.
        queue: Default::default(),
    }
}

/// The keys to use, with the changes of the `[keys]` table.
pub(crate) fn keymap(config: &Config, lang: Lang) -> Result<Keymap> {
    Keymap::new(&config.keys).map_err(|error| error.message(lang).into())
}

#[cfg(test)]
mod tests;
