use std::cell::RefCell;
use std::rc::Rc;

use tuisonic_domain::{Browse, GainMode};

use super::*;

#[test]
fn nothing_saved_means_the_defaults_and_the_player_volume() {
    let start = settings(Preferences::default(), &Config::default(), 0.8);
    assert_eq!(start.browse, Browse::Tags);
    assert_eq!(start.volume, 0.8);
    assert!(!start.shuffle);
    assert!(!start.hide_sidebar && !start.hide_stage && !start.hide_cover);
    assert!(!start.hide_words);
    assert_eq!(start.repeat, Repeat::default());
    assert_eq!(start.viz, Viz::default());
    assert_eq!(start.motion, Motion::default());
    assert_eq!((start.character, start.scene), (None, None));
}

#[test]
fn replaygain_comes_from_the_file_until_one_is_chosen() {
    let config = Config {
        playback: Some(tuisonic_config::Playback {
            replaygain: Some("album".to_owned()),
            ..Default::default()
        }),
        ..Config::default()
    };
    let start = settings(Preferences::default(), &config, 0.5);
    assert_eq!(
        (start.replaygain, start.chosen_replaygain),
        (GainMode::Album, None)
    );
    // Not chosen, not written: the configuration stays in charge.
    assert_eq!(preferences(&start).replaygain, None);
    let saved = Preferences {
        replaygain: Some("off".to_owned()),
        ..Preferences::default()
    };
    let start = settings(saved, &config, 0.5);
    assert_eq!(start.replaygain, GainMode::Off);
    assert_eq!(preferences(&start).replaygain.as_deref(), Some("off"));
}

#[test]
fn every_choice_survives_the_round_trip() {
    for (repeat, _) in REPEAT {
        for (viz, _) in VIZ {
            for (motion, _) in MOTION {
                let chosen = Settings {
                    volume: 0.35,
                    shuffle: true,
                    repeat,
                    hide_sidebar: true,
                    hide_stage: false,
                    hide_cover: true,
                    hide_words: true,
                    viz,
                    motion,
                    character: Some("cat".to_owned()),
                    scene: Some("lake".to_owned()),
                    browse: Browse::Folders,
                    chosen_browse: Some(Browse::Folders),
                    hidden_folders: ["3".to_owned()].into(),
                    theme: Some("latte".to_owned()),
                    replaygain: GainMode::Track,
                    chosen_replaygain: Some(GainMode::Track),
                    scrobble: true,
                    chosen_scrobble: Some(true),
                };
                let back = settings(preferences(&chosen), &Config::default(), 1.0);
                assert_eq!(format!("{back:?}"), format!("{chosen:?}"));
            }
        }
    }
}

#[test]
fn the_browse_mode_is_saved_and_wins_over_the_configured_one() {
    let config = Config {
        browse: Some("folders".to_owned()),
        ..Config::default()
    };
    let start = settings(Preferences::default(), &config, 0.5);
    assert_eq!(start.browse, Browse::Folders);

    for mode in [Browse::Tags, Browse::Folders] {
        let saved = preferences(&Settings {
            browse: mode,
            chosen_browse: Some(mode),
            ..start.clone()
        });
        assert_eq!(saved.browse.as_deref(), Some(mode.name()));
        assert_eq!(settings(saved, &config, 0.5).browse, mode);
    }
}

#[test]
fn an_unchosen_browse_mode_leaves_the_preference_as_it_was() {
    let config = Config {
        browse: Some("folders".to_owned()),
        ..Config::default()
    };
    // Nothing saved: nothing is written, so the configuration stays in charge.
    let start = settings(Preferences::default(), &config, 0.5);
    assert_eq!(preferences(&start).browse, None);

    let saved = Preferences {
        browse: Some("tags".to_owned()),
        ..Preferences::default()
    };
    let start = settings(saved, &config, 0.5);
    assert_eq!(preferences(&start).browse.as_deref(), Some("tags"));
}

#[test]
fn values_out_of_range_or_unknown_are_tamed() {
    let odd = Preferences {
        volume: Some(200),
        repeat: Some("twice".to_owned()),
        visualiser: Some(String::new()),
        ..Preferences::default()
    };
    let start = settings(odd, &Config::default(), 0.5);
    assert_eq!(start.volume, 1.0);
    assert_eq!(start.repeat, Repeat::default());
    assert_eq!(start.viz, Viz::default());

    for (volume, percent) in [(7.0, 100), (-1.0, 0), (f32::NAN, 0), (0.555, 56)] {
        let chosen = Settings {
            volume,
            ..settings(Preferences::default(), &Config::default(), 0.5)
        };
        assert_eq!(preferences(&chosen).volume, Some(percent), "{volume}");
    }
}

#[test]
fn no_hidden_folders_leave_no_key_behind() {
    let start = settings(Preferences::default(), &Config::default(), 0.5);
    assert!(start.hidden_folders.is_empty());
    assert_eq!(preferences(&start).hidden_folders, None);
}

#[test]
fn no_motion_needs_a_non_empty_value() {
    assert!(!no_motion(None));
    assert!(!no_motion(Some(OsString::new())));
    assert!(no_motion(Some("1".into())));
    assert!(no_motion(Some("0".into())));
}

#[test]
fn the_interface_starts_from_what_was_saved_and_stores_changes() {
    let saved = Preferences {
        volume: Some(40),
        ..Preferences::default()
    };
    let stored = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&stored);
    let art = Some(PathBuf::from("/art"));
    let config = Config::default();
    let still = Some("1".into());
    let mut memory = memory(saved, &config, 0.8, still, art.clone(), move |p| {
        sink.borrow_mut().push(p)
    });
    assert_eq!(memory.settings.volume, 0.4);
    assert_eq!(memory.art, art);
    assert!(memory.still);

    let mut changed = memory.settings.clone();
    changed.shuffle = true;
    (memory.save)(&changed);

    assert_eq!(*stored.borrow(), [preferences(&changed)]);
}

#[test]
fn the_shown_server_has_no_credentials() {
    for (url, shown) in [
        (
            "https://ana:clave@musica.example/sub", // secret-scan:allow
            "https://musica.example/sub",
        ),
        ("ana@musica.example", "musica.example"),
        ("http://musica.example/@x", "http://musica.example/@x"),
    ] {
        assert_eq!(without_credentials(url), shown);
    }
    let home = Some(Path::new("/home/ana"));
    assert_eq!(shorten(Path::new("/home/ana/a.toml"), home), "~/a.toml");
    assert_eq!(shorten(Path::new("/etc/a.toml"), home), "/etc/a.toml");
}

#[test]
fn a_wrong_keys_table_is_told_in_the_language() {
    let mut config = Config::default();
    assert!(keymap(&config, Lang::Es).is_ok());
    config.keys.insert("next".into(), vec!["p".into()]);
    for (lang, said) in [(Lang::Es, "está asignada"), (Lang::En, "is bound to both")] {
        let Err(error) = keymap(&config, lang) else {
            panic!("`p` is taken");
        };
        assert!(error.to_string().contains(said), "{error}");
    }
}
