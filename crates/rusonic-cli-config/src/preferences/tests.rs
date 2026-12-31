use std::fs;
use std::path::PathBuf;

use rusonic_cli_domain::Lang;
use tempfile::TempDir;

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

/// An empty folder with the paths of the new file and the old one.
fn paths() -> (TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("config.toml");
    let legacy = dir.path().join("preferences.toml");
    (dir, config, legacy)
}

fn load(config: &std::path::Path) -> Preferences {
    let (loaded, warning) = Preferences::load_from(config, None);
    assert!(warning.is_none(), "{warning:?}");
    loaded
}

fn read(path: &std::path::Path) -> String {
    fs::read_to_string(path).expect("read")
}

#[test]
fn the_old_file_was_in_the_app_folder() {
    // Only computes the path; nothing is read or written.
    let path = Preferences::legacy_path().expect("home directory");
    assert!(path.ends_with("airsonic-cli/preferences.toml"), "{path:?}");
}

#[test]
fn a_missing_file_gives_defaults_and_creates_nothing() {
    let (_dir, config, legacy) = paths();
    let (loaded, warning) = Preferences::load_from(&config, Some(&legacy));
    assert_eq!(loaded, Preferences::default());
    assert!(warning.is_none());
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
    let (_dir, config, _) = paths();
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
    let (_dir, config, _) = paths();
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
    let (_dir, config, _) = paths();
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
    let (_dir, config, _) = paths();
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
    let (_dir, config, _) = paths();
    fs::write(&config, HAND_WRITTEN).expect("seed");
    Preferences::default().save_to(&config).expect("save");
    assert_eq!(read(&config), HAND_WRITTEN);
}

#[test]
fn a_broken_file_is_not_overwritten() {
    let (_dir, config, _) = paths();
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
    let (_dir, config, _) = paths();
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
    let (_dir, config, _) = paths();
    fs::write(&config, "state = 1\n").expect("seed");
    assert_eq!(load(&config), Preferences::default());
    everything().save_to(&config).expect("save");
    assert_eq!(load(&config), everything());
}

#[test]
fn the_old_file_moves_into_the_configuration_once() {
    let (_dir, config, legacy) = paths();
    fs::write(&config, HAND_WRITTEN).expect("seed");
    let old = "volume = 35\nhidden_folders = [\"1\", \"4\"]\nfuture = 1\n";
    fs::write(&legacy, old).expect("seed");
    let expected = Preferences {
        volume: Some(35),
        hidden_folders: Some(vec!["1".into(), "4".into()]),
        ..Preferences::default()
    };

    let (loaded, warning) = Preferences::load_from(&config, Some(&legacy));
    assert!(warning.is_none(), "{warning:?}");
    assert_eq!(loaded, expected);
    let text = read(&config);
    assert!(text.starts_with(HAND_WRITTEN), "{text}");
    assert!(!legacy.exists());
    assert_eq!(read(&legacy.with_extension("toml.bak")), old);

    let (again, warning) = Preferences::load_from(&config, Some(&legacy));
    assert!(warning.is_none(), "{warning:?}");
    assert_eq!(again, expected);
    assert_eq!(read(&config), text);
}

#[test]
fn migrating_without_a_configuration_creates_only_the_state() {
    let (_dir, config, legacy) = paths();
    fs::write(&legacy, "shuffle = true\n").expect("seed");
    let (loaded, warning) = Preferences::load_from(&config, Some(&legacy));
    assert!(warning.is_none(), "{warning:?}");
    assert_eq!(loaded.shuffle, Some(true));
    assert_eq!(read(&config), "[state]\nshuffle = true\n");
}

#[test]
fn migrating_only_fills_in_what_is_missing() {
    let (_dir, config, legacy) = paths();
    fs::write(&config, "[state]\nvolume = 70\n").expect("seed");
    fs::write(&legacy, "volume = 10\nstage = false\n").expect("seed");
    let (loaded, _) = Preferences::load_from(&config, Some(&legacy));
    assert_eq!((loaded.volume, loaded.stage), (Some(70), Some(false)));
    assert_eq!(read(&config), "[state]\nvolume = 70\nstage = false\n");
}

#[test]
fn an_old_file_with_nothing_to_move_is_just_retired() {
    let (_dir, config, legacy) = paths();
    fs::write(&legacy, "").expect("seed");
    let (_, warning) = Preferences::load_from(&config, Some(&legacy));
    assert!(warning.is_none(), "{warning:?}");
    assert!(!config.exists() && !legacy.exists());
}

#[test]
fn a_corrupt_old_file_is_left_where_it_is() {
    let (_dir, config, legacy) = paths();
    fs::write(&legacy, "volume = [unclosed").expect("seed");
    let (loaded, warning) = Preferences::load_from(&config, Some(&legacy));
    assert_eq!(loaded, Preferences::default());
    assert!(warning.is_none());
    assert!(legacy.exists() && !config.exists());
}

#[test]
fn a_rename_that_fails_is_a_warning_and_nothing_is_lost() {
    let (_dir, config, legacy) = paths();
    fs::write(&legacy, "volume = 35\n").expect("seed");
    // A folder with something inside cannot be replaced by a file.
    fs::create_dir_all(legacy.with_extension("toml.bak").join("x")).expect("mkdir");
    let (loaded, warning) = Preferences::load_from(&config, Some(&legacy));
    assert_eq!(loaded.volume, Some(35));
    assert_eq!(load(&config).volume, Some(35));
    assert!(legacy.exists());
    let warning = warning.expect("warning");
    assert!(matches!(warning, ConfigError::Retire { .. }), "{warning:?}");
    assert!(warning.to_string().contains("could not be renamed"));
    assert!(warning.message(Lang::Es).contains("no se pudo renombrar"));
}

#[test]
fn a_migration_that_cannot_write_keeps_the_old_file() {
    let (_dir, config, legacy) = paths();
    fs::write(&config, "[server\n").expect("seed");
    fs::write(&legacy, "volume = 35\n").expect("seed");
    let (loaded, warning) = Preferences::load_from(&config, Some(&legacy));
    assert_eq!(loaded.volume, Some(35));
    assert!(matches!(warning, Some(ConfigError::Syntax { .. })));
    assert!(legacy.exists());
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
