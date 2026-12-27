//! Where files go: the XDG base directories, or `Library` on macOS.

use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

const APP: &str = "airsonic-cli";

/// Kinds of files, each with its own place.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Config,
    Data,
    State,
}

impl Kind {
    /// The variable that overrides the place, and the place under the home.
    fn xdg(self) -> (&'static str, &'static str) {
        match self {
            Self::Config => ("XDG_CONFIG_HOME", ".config"),
            Self::Data => ("XDG_DATA_HOME", ".local/share"),
            Self::State => ("XDG_STATE_HOME", ".local/state"),
        }
    }
}

/// The directory for `kind`, given the environment and the home directory.
fn locate(
    kind: Kind,
    macos: bool,
    env: impl Fn(&str) -> Option<OsString>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    let home = home.filter(|h| !h.as_os_str().is_empty());
    if macos {
        return Some(home?.join("Library/Application Support").join(APP));
    }
    let (variable, place) = kind.xdg();
    // The specification says to ignore relative paths.
    let chosen = env(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    Some(chosen.or_else(|| Some(home?.join(place)))?.join(APP))
}

fn here(kind: Kind) -> Option<PathBuf> {
    locate(
        kind,
        cfg!(target_os = "macos"),
        |name| env::var_os(name),
        env::home_dir(),
    )
}

/// Directory of the configuration file.
pub(crate) fn config_dir() -> Option<PathBuf> {
    here(Kind::Config)
}

/// Directory of what is remembered between sessions.
pub(crate) fn state_dir() -> Option<PathBuf> {
    here(Kind::State)
}

/// Directory of the user's own files, such as pixel art.
pub fn data_dir() -> Option<PathBuf> {
    here(Kind::Data)
}

#[cfg(test)]
mod tests;
