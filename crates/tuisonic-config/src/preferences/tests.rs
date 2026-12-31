use std::fs;
use std::path::PathBuf;

use tempfile::TempDir;
use tuisonic_domain::Lang;

use super::Preferences;
use crate::config::Config;
use crate::error::ConfigError;

const HAND_WRITTEN: &str = "\
# Mi configuración
language = 'es' # en castellano

# El server de casa
[server]
url = \"https://music.example.test\" # sin barra final
username = \"ana\"
# password_command = [\"pass\", \"show\", \"airsonic\"]
";

fn everything() -> Preferences {
    Preferences {
        volume: Some(35),
        shuffle: Some(true),
        repeat: Some("all".into()),
        library: Some(false),
        stage: Some(true),
        cover: Some(false),
        words: Some(false),
        visualiser: Some("mirror".into()),
        animations: Some("reduced".into()),
        character: Some("fox".into()),
        scene: Some("campsite".into()),
        browse: Some("folders".into()),
        hidden_folders: Some(vec!["1".into(), "4".into()]),
        theme: Some("latte".into()),
        replaygain: Some("album".into()),
        scrobble: Some(true),
    }
}

/// An empty folder with the path of the configuration file.
fn paths() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("config.toml");
    (dir, config)
}

fn load(config: &std::path::Path) -> Preferences {
    Preferences::load_from(config)
}

fn read(path: &std::path::Path) -> String {
    fs::read_to_string(path).expect("read")
}

#[test]
fn a_missing_file_gives_defaults_and_creates_nothing() {
    let (_dir, config) = paths();
    assert_eq!(load(&config), Preferences::default());
    assert!(!config.exists());
}

#[test]
fn a_directory_in_place_of_the_file_gives_defaults() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(load(dir.path()), Preferences::default());
}

#[test]
fn every_preference_survives_a_save_and_load() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("config.toml");
    everything()
        .save_to(&path)
        .expect("save creates the folder");
    let text = read(&path);
    assert!(text.starts_with("[state]\n"), "{text}");
    assert!(text.contains("hidden_folders = [\"1\", \"4\"]"), "{text}");
    assert_eq!(load(&path), everything());
    // A file with only the state is a valid configuration.
    assert_eq!(Config::load_from(&path).expect("valid"), Config::default());
}

#[test]
fn saving_keeps_the_server_and_the_comments() {
    let (_dir, config) = paths();
    fs::write(&config, HAND_WRITTEN).expect("seed");
    everything().save_to(&config).expect("save");
    let text = read(&config);
    assert!(text.starts_with(HAND_WRITTEN), "{text}");
    assert_eq!(load(&config), everything());
    let server = Config::load_from(&config).expect("valid").server;
    assert_eq!(server.expect("server").username, "ana");
}

#[test]
fn saving_leaves_the_keys_table_as_written() {
    let (_dir, config) = paths();
    let keys = "# mis atajos\n[keys]\nnext = [\"n\", \"Ctrl+n\"] # dos\nquit = []\n";
    fs::write(&config, keys).expect("seed");
    everything().save_to(&config).expect("save");
    let text = read(&config);
    assert!(text.starts_with(keys), "{text}");
    // Nor does saving the server, later changes included.
    let mut loaded = Config::load_from(&config).expect("valid");
    loaded.language = Some("en".into());
    loaded.save_to(&config).expect("save");
    Preferences::default().save_to(&config).expect("save");
    let text = read(&config);
    assert!(text.contains(keys), "{text}");
    assert_eq!(Config::load_from(&config).expect("valid").keys, loaded.keys);
}

#[test]
fn a_change_keeps_the_comments_of_the_state_and_keys_it_does_not_know() {
    let (_dir, config) = paths();
    let text = "[state]\n# bajito\nvolume = 10 # de noche\nrepeat = 'one'\nfuture = 1\n";
    fs::write(&config, text).expect("seed");
    let mut chosen = load(&config);
    chosen.volume = Some(20);
    chosen.save_to(&config).expect("save");
    let expected = text.replace("volume = 10", "volume = 20");
    assert_eq!(read(&config), expected);
}

#[test]
fn an_unset_choice_is_removed_from_the_file() {
    let (_dir, config) = paths();
    everything().save_to(&config).expect("save");
    Preferences {
        volume: Some(80),
        ..Preferences::default()
    }
    .save_to(&config)
    .expect("save");
    assert_eq!(read(&config), "[state]\nvolume = 80\n");
}

#[test]
fn nothing_chosen_adds_no_table() {
    let (_dir, config) = paths();
    fs::write(&config, HAND_WRITTEN).expect("seed");
    Preferences::default().save_to(&config).expect("save");
    assert_eq!(read(&config), HAND_WRITTEN);
}

#[test]
fn a_broken_file_is_not_overwritten() {
    let (_dir, config) = paths();
    fs::write(&config, "[server\n").expect("seed");
    let err = everything().save_to(&config).expect_err("not TOML");
    assert!(matches!(err, ConfigError::Syntax { .. }), "{err:?}");
    assert!(err.to_string().starts_with("invalid configuration in "));
    assert!(err.message(Lang::Es).starts_with("configuración inválida"));
    assert_eq!(read(&config), "[server\n");
    assert_eq!(load(&config), Preferences::default());
}

#[test]
fn a_wrong_value_only_loses_its_own_key() {
    let (_dir, config) = paths();
    fs::write(
        &config,
        "[state]\nvolume = 300\nshuffle = \"yes\"\nrepeat = \"one\"\nhidden_folders = [\"1\", 2]\n",
    )
    .expect("seed");
    let expected = Preferences {
        repeat: Some("one".into()),
        ..Preferences::default()
    };
    assert_eq!(load(&config), expected);
    assert!(Config::load_from(&config).is_ok());
}

#[test]
fn a_state_that_is_not_a_table_is_ignored_and_replaced() {
    let (_dir, config) = paths();
    fs::write(&config, "state = 1\n").expect("seed");
    assert_eq!(load(&config), Preferences::default());
    everything().save_to(&config).expect("save");
    assert_eq!(load(&config), everything());
}

#[cfg(unix)]
#[test]
fn the_saved_file_is_private_and_a_link_to_it_survives() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = tempfile::tempdir().expect("tempdir");
    let real = dir.path().join("dotfiles.toml");
    let link = dir.path().join("config.toml");
    fs::write(&real, "").expect("seed");
    symlink(&real, &link).expect("link");
    everything().save_to(&link).expect("save");
    assert!(fs::symlink_metadata(&link).expect("stat").is_symlink());
    assert_eq!(load(&real), everything());
    let mode = fs::metadata(&real).expect("stat").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn saving_under_a_regular_file_is_an_io_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, "x").expect("seed");
    let err = everything()
        .save_to(&blocker.join("config.toml"))
        .expect_err("parent is a file");
    assert!(matches!(err, ConfigError::Io { .. }), "{err:?}");
}

#[test]
fn saving_onto_a_directory_is_an_io_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = everything().save_to(dir.path()).expect_err("a directory");
    assert!(matches!(err, ConfigError::Io { .. }), "{err:?}");
}

#[test]
fn saving_to_a_root_path_has_no_parent_directory() {
    let err = Preferences::default()
        .save_to(std::path::Path::new("/"))
        .expect_err("no parent");
    assert!(matches!(err, ConfigError::NoConfigDir), "{err:?}");
}
