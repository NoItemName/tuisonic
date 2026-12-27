use std::fs;

use super::Preferences;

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
    }
}

#[test]
fn the_state_file_lives_in_the_app_folder() {
    // Only computes the path; nothing is read or written.
    let path = Preferences::path().expect("home directory");
    assert!(path.ends_with("airsonic-cli/preferences.toml"), "{path:?}");
}

#[test]
fn a_missing_file_gives_defaults() {
    let dir = tempfile::tempdir().expect("tempdir");
    let loaded = Preferences::load_from(&dir.path().join("preferences.toml"));
    assert_eq!(loaded, Preferences::default());
    assert_eq!(loaded.volume, None);
    assert_eq!(loaded.character, None);
}

#[test]
fn a_directory_in_place_of_the_file_gives_defaults() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(Preferences::load_from(dir.path()), Preferences::default());
}

#[test]
fn every_preference_survives_a_save_and_load() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state").join("preferences.toml");
    everything()
        .save_to(&path)
        .expect("save creates the folder");
    let text = fs::read_to_string(&path).expect("read");
    for key in [
        "volume",
        "shuffle",
        "repeat",
        "library",
        "stage",
        "cover",
        "visualiser",
        "animations",
        "character",
        "scene",
    ] {
        assert!(text.contains(key), "{key} missing from {text}");
    }
    assert_eq!(Preferences::load_from(&path), everything());
}

#[test]
fn unset_preferences_are_left_out_of_the_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("preferences.toml");
    Preferences {
        volume: Some(80),
        ..Preferences::default()
    }
    .save_to(&path)
    .expect("save");
    let text = fs::read_to_string(&path).expect("read");
    assert!(text.contains("volume = 80"));
    assert!(!text.contains("scene"));
    assert_eq!(Preferences::load_from(&path).scene, None);
}

#[test]
fn corrupt_text_gives_defaults() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("preferences.toml");
    fs::write(&path, "volume = [unclosed").expect("seed");
    assert_eq!(Preferences::load_from(&path), Preferences::default());
}

#[test]
fn a_value_of_the_wrong_type_gives_defaults_for_the_whole_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("preferences.toml");
    fs::write(&path, "shuffle = true\nvolume = \"loud\"\n").expect("seed");
    assert_eq!(Preferences::load_from(&path), Preferences::default());
}

#[test]
fn a_volume_out_of_range_gives_defaults() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("preferences.toml");
    fs::write(&path, "volume = 300\n").expect("seed");
    assert_eq!(Preferences::load_from(&path), Preferences::default());
}

#[test]
fn unknown_keys_are_ignored_and_known_ones_kept() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("preferences.toml");
    fs::write(&path, "future_option = 1\nrepeat = \"one\"\n").expect("seed");
    let loaded = Preferences::load_from(&path);
    assert_eq!(loaded.repeat.as_deref(), Some("one"));
    assert_eq!(loaded.volume, None);
}

#[cfg(unix)]
#[test]
fn saved_preferences_are_private() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("preferences.toml");
    everything().save_to(&path).expect("save");
    let mode = fs::metadata(&path).expect("stat").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn saving_under_a_regular_file_is_an_io_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, "x").expect("seed");
    let err = everything()
        .save_to(&blocker.join("preferences.toml"))
        .expect_err("parent is a file");
    assert!(matches!(err, crate::ConfigError::Io { .. }), "{err:?}");
}

#[test]
fn saving_to_a_root_path_has_no_parent_directory() {
    let err = Preferences::default()
        .save_to(std::path::Path::new("/"))
        .expect_err("no parent");
    assert!(matches!(err, crate::ConfigError::NoConfigDir), "{err:?}");
}
