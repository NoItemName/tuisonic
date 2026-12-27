use std::cell::RefCell;
use std::rc::Rc;

use super::*;

#[test]
fn nothing_saved_means_the_defaults_and_the_player_volume() {
    let start = settings(Preferences::default(), 0.8);
    assert_eq!(start.volume, 0.8);
    assert!(!start.shuffle);
    assert!(!start.hide_sidebar && !start.hide_stage && !start.hide_cover);
    assert_eq!(start.repeat, Repeat::default());
    assert_eq!(start.viz, Viz::default());
    assert_eq!(start.motion, Motion::default());
    assert_eq!((start.character, start.scene), (None, None));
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
                    viz,
                    motion,
                    character: Some("cat".to_owned()),
                    scene: Some("lake".to_owned()),
                };
                let back = settings(preferences(&chosen), 1.0);
                assert_eq!(format!("{back:?}"), format!("{chosen:?}"));
            }
        }
    }
}

#[test]
fn values_out_of_range_or_unknown_are_tamed() {
    let odd = Preferences {
        volume: Some(200),
        repeat: Some("twice".to_owned()),
        visualiser: Some(String::new()),
        ..Preferences::default()
    };
    let start = settings(odd, 0.5);
    assert_eq!(start.volume, 1.0);
    assert_eq!(start.repeat, Repeat::default());
    assert_eq!(start.viz, Viz::default());

    for (volume, percent) in [(7.0, 100), (-1.0, 0), (f32::NAN, 0), (0.555, 56)] {
        let chosen = Settings {
            volume,
            ..settings(Preferences::default(), 0.5)
        };
        assert_eq!(preferences(&chosen).volume, Some(percent), "{volume}");
    }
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
    let mut memory = memory(saved, 0.8, Some("1".into()), art.clone(), move |p| {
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
