//! The queue kept between sessions, scrobbles and lyrics, on screen.

use std::{cell::RefCell, rc::Rc};

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use tuisonic_app::{Motion, Settings, Snapshot};
use tuisonic_domain::LyricLine;

use super::*;

type Saved = Rc<RefCell<Vec<Snapshot>>>;

/// Started with `settings` and the queue `saved` last time.
fn ui((width, height): (u16, u16), settings: Settings, saved: Option<Snapshot>) -> (Ui, Saved) {
    let written = Saved::default();
    let sink = written.clone();
    let mut ui = Ui::unstarted(width, height);
    ui.shell.recall(Memory {
        settings,
        still: false,
        art: None,
        about: About::default(),
        themes: Vec::new(),
        warnings: Vec::new(),
        save: Box::new(|_| {}),
        queue: QueueMemory {
            saved,
            save: Some(Box::new(move |s| sink.borrow_mut().push(s))),
        },
        keys: Default::default(),
    });
    ui.start();
    (ui, written)
}

/// No animations, so that long waits are quick.
fn still() -> Settings {
    Settings {
        motion: Motion::Off,
        ..Settings::default()
    }
}

fn scrobbling() -> Settings {
    Settings {
        scrobble: true,
        ..still()
    }
}

fn kept() -> Snapshot {
    Snapshot {
        songs: (1..=3).map(song).collect::<Vec<_>>().into(),
        order: [0, 1, 2].into(),
        current: Some(1),
        position: Duration::from_secs(60),
    }
}

/// The player says the current track is being heard.
fn started(ui: &mut Ui) {
    let token = ui.shell.state.status.token.expect("playing");
    ui.events.send(PlayerEvent::Started(token)).unwrap();
    ui.settle();
}

#[test]
fn the_last_queue_is_shown_paused_and_plays_from_there() {
    let (mut ui, written) = ui((80, 24), still(), Some(kept()));
    ui.ms(20_000);
    let screen = ui.screen();
    assert!(screen.contains("⏸ Tema 02"), "{screen}");
    assert!(screen.contains("1:00"), "{screen}");
    assert_eq!(ui.player.count("play"), 0, "no audio is asked for");
    assert!(written.borrow().is_empty(), "nothing changed");

    ui.keys(" ");
    assert_eq!(ui.player.count("play"), 1);
    assert_eq!(ui.player.count("seek 60"), 1);
    assert_eq!(ui.shell.state.status.position, Duration::from_secs(60));
}

#[test]
fn the_queue_is_saved_when_it_changes_and_the_position_now_and_then() {
    let (mut ui, written) = ui((80, 24), still(), None);
    ui.ms(2000);
    assert!(written.borrow().is_empty());
    ui.play();
    ui.ms(1000);
    assert_eq!(written.borrow().len(), 1);
    assert_eq!(written.borrow()[0].songs.len(), 3);

    ui.player.deck().status.position = Duration::from_secs(30);
    ui.ms(5000);
    assert_eq!(written.borrow().len(), 1, "too soon for the position");
    ui.ms(11_000);
    assert_eq!(written.borrow().len(), 2);
    let (first, second) = {
        let written = written.borrow();
        (written[0].clone(), written[1].clone())
    };
    assert_eq!(second.position, Duration::from_secs(30));
    // The songs are copied only when they change.
    assert!(Arc::ptr_eq(&first.songs, &second.songs));

    // Leaving saves at once.
    ui.player.deck().status.position = Duration::from_secs(31);
    ui.turn();
    ui.shell.remember(true);
    assert_eq!(written.borrow().len(), 3);
}

#[test]
fn an_emptied_queue_is_remembered_too() {
    let (mut ui, written) = ui((80, 24), still(), Some(kept()));
    ui.keys("5");
    for _ in 0..3 {
        ui.keys("d");
    }
    ui.ms(1000);
    let last = written.borrow().last().cloned().expect("saved");
    assert!(last.songs.is_empty() && last.current.is_none());
    assert_eq!(ui.player.count("play"), 0);
}

#[test]
fn a_play_is_scrobbled_without_getting_in_the_way() {
    let (mut ui, _) = ui((80, 24), scrobbling(), None);
    ui.library.set().profile.open_subsonic = true;
    ui.play();
    started(&mut ui);
    assert_eq!(ui.library.asked("scrobble s1 false"), 1);
    ui.ms(98_000);
    assert_eq!(ui.library.asked("scrobble s1 true"), 0);
    ui.ms(3000);
    ui.settle();
    assert_eq!(ui.library.asked("scrobble s1 true"), 1);
}

#[test]
fn what_the_server_cannot_take_is_not_sent() {
    for (profile, announced, submitted) in [
        (
            // Airsonic counts what is announced.
            ServerProfile::default(),
            0,
            1,
        ),
        (
            ServerProfile {
                server_type: Some("rusonic".into()),
                open_subsonic: true,
                ..ServerProfile::default()
            },
            0,
            1,
        ),
        (
            ServerProfile {
                api_version: Some("1.4.0".into()),
                ..ServerProfile::default()
            },
            0,
            0,
        ),
    ] {
        let (mut ui, _) = ui((80, 24), scrobbling(), None);
        ui.library.set().profile = profile;
        ui.play();
        started(&mut ui);
        ui.ms(101_000);
        ui.settle();
        assert_eq!(ui.library.asked("scrobble s1 false"), announced);
        assert_eq!(ui.library.asked("scrobble s1 true"), submitted);
    }
}

#[test]
fn a_failed_scrobble_is_told_only_once() {
    let (mut ui, _) = ui((80, 24), scrobbling(), None);
    ui.library.set().profile.open_subsonic = true;
    ui.play();
    ui.library.set().error = Some(SourceError::Forbidden);
    started(&mut ui);
    assert!(ui.screen().contains("scrobble"), "{}", ui.screen());
    ui.ms(5000);
    started(&mut ui);
    assert_eq!(ui.library.asked("scrobble s1 false"), 2);
    assert!(!ui.screen().contains("scrobble"), "{}", ui.screen());
}

fn words(synced: bool, lines: usize) -> Lyrics {
    Lyrics {
        synced,
        lines: (1..=lines)
            .map(|n| LyricLine {
                at: synced.then(|| Duration::from_secs(n as u64 * 10)),
                text: format!("verso {n:02}"),
            })
            .collect(),
    }
}

fn mouse(ui: &mut Ui, kind: MouseEventKind, at: Position) {
    ui.ms(500);
    ui.send(Event::Mouse(MouseEvent {
        kind,
        column: at.x,
        row: at.y,
        modifiers: KeyModifiers::NONE,
    }));
    ui.settle();
}

/// Playing the first song with the lyrics on screen.
fn reading(size: (u16, u16), lyrics: Option<Lyrics>) -> Ui {
    let (mut ui, _) = ui(size, still(), None);
    ui.library.set().lyrics = lyrics;
    ui.play();
    ui.keys("y");
    ui
}

#[test]
fn timed_lyrics_follow_the_song_even_on_a_small_screen() {
    let mut ui = reading((60, 15), Some(words(true, 30)));
    assert!(ui.screen().contains("Letra"), "{}", ui.screen());
    assert!(ui.screen().contains("verso 01"), "{}", ui.screen());
    ui.player.deck().status.position = Duration::from_secs(205);
    ui.ms(1500);
    let screen = ui.screen();
    assert!(screen.contains("verso 20"), "{screen}");
    assert!(!screen.contains("verso 01"), "{screen}");
    let at = ui.find("verso 20");
    let accent = ui.buffer()[(at.x, at.y)].fg;
    let other = ui.find("verso 19");
    assert_ne!(accent, ui.buffer()[(other.x, other.y)].fg);
    // Keys do not move them: the song does.
    ui.keys("jj");
    assert!(ui.screen().contains("verso 20"), "{}", ui.screen());
    // A click on a line goes there.
    mouse(&mut ui, MouseEventKind::Down(MouseButton::Left), other);
    assert_eq!(ui.player.count("seek 190"), 1);
}

#[test]
fn plain_lyrics_are_scrolled_by_hand() {
    let mut ui = reading((100, 30), Some(words(false, 60)));
    assert!(ui.screen().contains("verso 01"), "{}", ui.screen());
    ui.keys("jj");
    assert!(!ui.screen().contains("verso 02"), "{}", ui.screen());
    ui.key(KeyCode::End);
    assert!(ui.screen().contains("verso 60"), "{}", ui.screen());
    ui.key(KeyCode::Home);
    let inside = ui.find("verso 03");
    mouse(&mut ui, MouseEventKind::ScrollDown, inside);
    assert!(!ui.screen().contains("verso 01"), "{}", ui.screen());
    mouse(&mut ui, MouseEventKind::ScrollUp, inside);
    assert!(ui.screen().contains("verso 01"), "{}", ui.screen());
    // Without a time there is nowhere to jump to.
    mouse(&mut ui, MouseEventKind::Down(MouseButton::Left), inside);
    assert_eq!(ui.player.count("seek"), 0);
}

#[test]
fn the_button_shows_and_hides_the_lyrics() {
    let mut ui = reading((100, 30), Some(words(false, 3)));
    let button = ui.find("[ Ocultar letra");
    mouse(&mut ui, MouseEventKind::Down(MouseButton::Left), button);
    assert!(!ui.screen().contains("verso 01"), "{}", ui.screen());
    let button = ui.find("[ Letra");
    mouse(&mut ui, MouseEventKind::Down(MouseButton::Left), button);
    assert!(ui.screen().contains("verso 01"), "{}", ui.screen());
    assert_eq!(ui.library.asked("lyrics"), 1);
}

#[test]
fn the_lyrics_button_names_the_key_in_use() {
    let mut ui = reading((100, 30), Some(words(false, 3)));
    assert!(ui.screen().contains("letra (y)"), "{}", ui.screen());
    let keys = [("lyrics".to_owned(), vec!["F4".to_owned()])].into();
    ui.shell.keys = crate::Keymap::new(&keys).expect("keys");
    ui.key(KeyCode::F(4));
    assert!(ui.screen().contains("[ Letra (F4) ]"), "{}", ui.screen());
}

#[test]
fn missing_and_failed_lyrics_say_so() {
    let ui = reading((60, 15), None);
    assert!(ui.screen().contains("no tiene"), "{}", ui.screen());

    let (mut ui, _) = self::ui((100, 30), still(), None);
    ui.keys("y");
    assert!(ui.screen().contains("Nada en"), "{}", ui.screen());
    ui.keys("y");
    ui.key(KeyCode::Esc);
    ui.play();
    ui.library.set().error = Some(SourceError::Forbidden);
    ui.keys("y");
    assert!(ui.screen().contains("no se pudo"), "{}", ui.screen());
}

/// Playing on a screen of `size`, at the second line of the lyrics.
fn singing(size: (u16, u16), text: &str) -> Ui {
    let (mut ui, _) = ui(size, still(), None);
    let mut lyrics = words(true, 3);
    lyrics.lines[1].text = text.into();
    ui.library.set().lyrics = Some(lyrics);
    ui.play();
    ui.ms(500);
    ui.player.deck().status.position = Duration::from_secs(21);
    ui.ms(500);
    ui
}

#[test]
fn the_stage_shows_the_line_being_sung_in_a_box() {
    // Without animations too.
    let mut ui = singing((200, 50), "hola");
    let at = ui.find("hola");
    let theme = ui.buffer()[(0, 0)].bg;
    for x in at.x - 1..at.x + 10 {
        assert_eq!(ui.buffer()[(x, at.y)].bg, theme);
    }
    assert_eq!(ui.buffer()[(at.x - 2, at.y)].symbol(), "│");
    // Near the bottom of the stage.
    assert!(at.y > 38, "{}", ui.screen());
    ui.player.deck().status.position = Duration::from_secs(31);
    ui.ms(500);
    assert!(ui.screen().contains("verso 03") && !ui.screen().contains("hola"));
    ui.player.deck().status.position = Duration::from_secs(50);
    ui.ms(500);
    assert!(!ui.screen().contains("verso 03"), "{}", ui.screen());
    assert_eq!(ui.library.asked("lyrics"), 1);
}

#[test]
fn the_box_follows_the_stage_to_the_other_views_and_is_never_twice() {
    let mut ui = singing((160, 45), "hola");
    let count = |ui: &Ui| ui.screen().matches("hola").count();
    assert_eq!(count(&ui), 1);
    ui.keys("w");
    assert_eq!(count(&ui), 0);
    ui.keys("wb");
    assert_eq!(count(&ui), 1);
    ui.keys("bV");
    assert_eq!(count(&ui), 1);
    ui.keys("y");
    assert_eq!(count(&ui), 1);
    ui.keys("yVe");
    assert_eq!(count(&ui), 0);
    assert_eq!(ui.library.asked("lyrics"), 1);
}

#[test]
fn long_lines_wrap_and_a_small_stage_has_no_box() {
    let long = "palabra ".repeat(60);
    let ui = singing((200, 50), &long);
    let rows = ui
        .screen()
        .lines()
        .filter(|l| l.contains("palabra"))
        .count();
    assert_eq!(rows, 3);
    assert!(ui.screen().contains('…'));
    let mut ui = singing((60, 15), "hola");
    ui.keys("b");
    assert!(!ui.screen().contains("hola"), "{}", ui.screen());
}

#[test]
fn words_that_cannot_be_had_are_not_mentioned() {
    let (mut ui, _) = ui((200, 50), still(), None);
    ui.play();
    ui.library.set().error = Some(SourceError::Network("x".into()));
    ui.key(KeyCode::Char('n'));
    ui.ms(3000);
    assert_eq!(ui.library.asked("lyrics"), 2);
    assert!(!ui.screen().contains("no se pudo"), "{}", ui.screen());
    assert_ne!(ui.shell.scenery.mood, tuisonic_art::Mood::Offline);
}
