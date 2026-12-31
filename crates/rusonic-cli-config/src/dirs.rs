//! Where files go: the XDG base directories, or `Library` on macOS.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const APP: &str = "rusonic-cli";
/// The name before the rename: its folders are copied to the new ones on first run.
const LEGACY_APP: &str = "airsonic-cli";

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

/// The directory for `kind` of the program called `app`, given the
/// environment and the home directory.
fn locate(
    kind: Kind,
    app: &str,
    macos: bool,
    env: impl Fn(&str) -> Option<OsString>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    let home = home.filter(|h| !h.as_os_str().is_empty());
    if macos {
        return Some(home?.join("Library/Application Support").join(app));
    }
    let (variable, place) = kind.xdg();
    // The specification says to ignore relative paths.
    let chosen = env(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    Some(chosen.or_else(|| Some(home?.join(place)))?.join(app))
}

fn in_place(kind: Kind, app: &str) -> Option<PathBuf> {
    locate(
        kind,
        app,
        cfg!(target_os = "macos"),
        |name| env::var_os(name),
        env::home_dir(),
    )
}

fn here(kind: Kind) -> Option<PathBuf> {
    in_place(kind, APP)
}

/// Where the same kind of files lived before the rename.
fn legacy(kind: Kind) -> Option<PathBuf> {
    in_place(kind, LEGACY_APP)
}

/// Directory of the configuration file.
pub(crate) fn config_dir() -> Option<PathBuf> {
    here(Kind::Config)
}

/// Directory of what is remembered between sessions.
pub fn state_dir() -> Option<PathBuf> {
    here(Kind::State)
}

/// Directory of the user's own files, such as pixel art.
pub fn data_dir() -> Option<PathBuf> {
    here(Kind::Data)
}

/// Old state directory, which still holds the preferences of older versions.
pub(crate) fn legacy_state_dir() -> Option<PathBuf> {
    legacy(Kind::State)
}

/// Copies the config, data and state folders of the old name to the new
/// ones, for each one whose new folder does not exist yet. The old folders
/// stay where they are. Call it once, before anything reads these folders.
/// Errors are ignored: without the copy the program starts as a new one.
pub fn migrate_legacy_dirs() {
    for kind in [Kind::Config, Kind::Data, Kind::State] {
        if let (Some(old), Some(new)) = (legacy(kind), here(kind)) {
            let _ = copy_tree_if_missing(&old, &new);
        }
    }
}

/// Copies the folder `from` to `to`, unless `to` already exists or `from`
/// is not a folder. The copy is built beside `to` and renamed at the end, so
/// an interrupted copy is tried again on the next run. Existing files are
/// never overwritten, and permissions are kept.
pub(crate) fn copy_tree_if_missing(from: &Path, to: &Path) -> io::Result<()> {
    if !from.is_dir() || fs::symlink_metadata(to).is_ok() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut partial = to.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let _ = fs::remove_dir_all(&partial);
    copy_dir(from, &partial)?;
    fs::rename(&partial, to)
}

/// Copies a folder tree; files keep their permission bits.
fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), &target)?;
        }
    }
    fs::set_permissions(to, fs::metadata(from)?.permissions())
}

#[cfg(test)]
mod tests;
