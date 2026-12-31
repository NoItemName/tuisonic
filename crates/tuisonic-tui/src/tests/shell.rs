use std::{cell::RefCell, rc::Rc};

use crossterm::event::{KeyEventKind, KeyEventState};
use ratatui::{backend::Backend, style::Color};
use tuisonic_app::{Motion, Section, Setting, Settings, Viz};
use tuisonic_domain::{Browse, ThemeSpec};

use super::*;

const WIDE: (u16, u16) = (160, 45);

fn ui() -> Ui {
    Ui::new(WIDE.0, WIDE.1)
}

/// Turns taken and frames drawn while `ms` pass.
fn activity(ui: &mut Ui, ms: u64) -> (usize, usize) {
    let end = ui.script.now + Duration::from_millis(ms);
    let (mut turns, mut frames) = (0, 0);
    while ui.script.now < end {
        let before = ui.terminal.get_frame().count();
        ui.turn();
        turns += 1;
        frames += ui.terminal.get_frame().count() - before;
    }
    (turns, frames)
}

#[test]
fn the_search_waits_for_the_typing_to_pause() {
    let mut ui = ui();
    ui.keys("/");
    ui.key(KeyCode::Char('a'));
    ui.ms(100);
    ui.key(KeyCode::Char('b'));
    ui.ms(100);
    ui.key(KeyCode::Char('c'));
    ui.ms(150);
    assert_eq!(ui.library.asked("search"), 0);
    ui.ms(200);
    ui.settle();
    assert_eq!(ui.library.asked("search"), 1);
    assert_eq!(ui.library.asked("search abc"), 1);
    assert!(ui.screen().contains("Búsqueda «abc»"));
}

#[test]
fn a_late_answer_does_not_replace_a_newer_one() {
    let mut ui = ui();
    ui.keys("/");
    ui.paste("slow");
    ui.ms(400);
    assert!(ui.screen().contains("Cargando…"), "{}", ui.screen());
    ui.paste("er");
    ui.ms(400);
    ui.library.gate.add_permits(2);
    ui.settle();
    assert_eq!(ui.library.asked("search slow"), 2);
    assert!(ui.screen().contains("Tema 01 de slower"), "{}", ui.screen());
    assert!(!ui.screen().contains("Tema 01 de slow "));
}

#[test]
fn an_answer_after_the_search_is_cancelled_is_dropped() {
    let mut ui = ui();
    ui.keys("/");
    ui.paste("slow");
    ui.ms(400);
    ui.key(KeyCode::Esc);
    ui.library.gate.add_permits(1);
    ui.settle();
    assert!(ui.screen().contains("Artista 0000"), "{}", ui.screen());
    assert!(!ui.screen().contains("Tema 01 de slow"));
}

#[test]
fn empty_and_failed_searches_say_so() {
    let mut ui = ui();
    ui.keys("/none");
    ui.ms(400);
    ui.settle();
    assert!(ui.text_in(ui.shell.hits.list).contains("Sin resultados"));
    ui.library.set().error = Some(SourceError::Auth);
    ui.keys("x");
    ui.ms(400);
    ui.settle();
    assert!(
        ui.text_in(ui.shell.hits.list)
            .contains("✖ usuario o contraseña")
    );
    assert_eq!(ui.shell.mood(), Mood::Idle, "the server was reached");
}

#[test]
fn typing_does_nothing_but_type() {
    let mut ui = ui();
    ui.play();
    ui.keys("/");
    let calls = ui.player.deck().log.clone();
    let text: String = keys::BINDINGS
        .iter()
        .flat_map(|b| b.keys)
        .filter_map(|k| match k {
            KeyCode::Char(c) => Some(*c),
            _ => None,
        })
        .collect();
    ui.paste(&text);
    for code in [
        KeyCode::Tab,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Up,
        KeyCode::Home,
        KeyCode::PageDown,
        KeyCode::Delete,
    ] {
        ui.key(code);
    }
    let state = &ui.shell.state;
    assert_eq!(state.query, text);
    assert!(state.typing && !state.quit && !state.help && state.gallery.is_none());
    assert_eq!(state.section, Section::Random);
    assert_eq!(ui.player.deck().log, calls);
    assert!(ui.screen().contains("Enter o ↓ va a los resultados"));
    ui.key(KeyCode::Backspace);
    assert_eq!(ui.shell.state.query.len(), text.len() - 1);
    ui.key(KeyCode::Down);
    assert!(!ui.shell.state.typing);
}

#[test]
fn key_releases_and_other_events_are_ignored() {
    let mut ui = ui();
    ui.send(Event::Key(KeyEvent {
        code: KeyCode::Char('q'),
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Release,
        state: KeyEventState::NONE,
    }));
    ui.send(Event::Paste("q".into()));
    assert!(!ui.shell.state.quit);
}

#[test]
fn playback_keys_reach_the_player() {
    let mut ui = ui();
    ui.play();
    assert_eq!(ui.player.count("play"), 1);
    let url = ui.shell.source.track(9, &song(1)).url;
    assert!(url.expose().contains(SECRET));
    ui.keys(" ");
    ui.keys(" ");
    ui.keys(".");
    ui.keys(",");
    ui.keys("-");
    ui.keys("n");
    ui.keys("p");
    for (call, times) in [
        ("pause", 1),
        ("resume", 1),
        ("seek 10", 1),
        ("seek 0", 1),
        ("volume 0.45", 1),
        ("play", 3),
    ] {
        assert_eq!(ui.player.count(call), times, "{call}");
    }
    ui.keys("q");
    assert!(ui.shell.state.quit);
    assert_eq!(ui.player.count("stop"), 1);
}

#[test]
fn player_events_move_the_queue_on() {
    let mut ui = ui();
    ui.play();
    let first = ui.shell.state.status.token.unwrap();
    ui.events.send(PlayerEvent::Finished(first)).unwrap();
    ui.settle();
    assert!(ui.screen().contains("▶ Tema 02"), "{}", ui.screen());
    let second = ui.shell.state.status.token.unwrap();
    ui.events
        .send(PlayerEvent::Failed(second, "roto".into()))
        .unwrap();
    ui.settle();
    assert!(ui.screen().contains("No se pudo reproducir: roto"));
    assert!(ui.screen().contains("▶ Tema 03"));
    ui.ms(4500);
    assert!(!ui.screen().contains("No se pudo"), "the message expires");
}

#[test]
fn every_source_request_reaches_the_server() {
    let mut ui = ui();
    ui.enter();
    ui.enter();
    assert_eq!(ui.library.asked("artist ar0"), 1);
    assert_eq!(ui.library.asked("album al0"), 1);
    ui.keys("4");
    ui.enter();
    assert_eq!(ui.library.asked("playlist pl0"), 1);
    ui.keys("2a");
    assert_eq!(ui.library.asked("album al0"), 2);
    assert!(ui.screen().contains("3 tema(s) al final de la cola"));
    assert_eq!(ui.shell.state.queue.entries.len(), 3);
}

#[test]
fn the_character_follows_what_is_going_on() {
    let mut ui = Ui::unstarted(WIDE.0, WIDE.1);
    ui.library.set().error = Some(SourceError::Network("caído".into()));
    ui.start();
    assert_eq!(ui.shell.scenery.mood, Mood::Offline);
    ui.library.set().error = None;
    ui.keys("/slow");
    ui.ms(400);
    assert_eq!(ui.shell.scenery.mood, Mood::Search);
    ui.library.gate.add_permits(1);
    ui.settle();
    assert_eq!(ui.shell.scenery.mood, Mood::Idle);
    ui.key(KeyCode::Esc);
    ui.play();
    assert_eq!(ui.shell.scenery.mood, Mood::Dance);
    ui.keys(" ");
    assert_eq!(ui.shell.scenery.mood, Mood::Sleep);
}

#[test]
fn a_pure_tone_is_drawn_and_silence_stops_the_drawing() {
    // Narrow and short: only the small spectrum of the bottom bar animates.
    let mut ui = Ui::new(80, 24);
    ui.player.deck().tone = Some((440.0, 0.5));
    ui.play();
    let audio = ui.shell.analyser.audio();
    assert!(audio.level > 0.9, "{}", audio.level);
    let bar = |ui: &Ui| {
        let row = ui.line(23);
        row.chars().filter(|c| "▁▂▃▄▅▆▇█".contains(*c)).count()
    };
    assert!(bar(&ui) > 0, "{}", ui.screen());
    let (_, frames) = activity(&mut ui, 1000);
    assert!((25..=31).contains(&frames), "{frames} frames a second");
    ui.keys(" ");
    ui.ms(4000);
    assert!(!ui.shell.analyser.active());
    assert_eq!(bar(&ui), 0, "{}", ui.screen());
    let (turns, frames) = activity(&mut ui, 2000);
    assert_eq!(frames, 0);
    assert!(turns <= 11, "idle, yet woke {turns} times");
}

#[test]
fn the_stage_animates_at_the_pace_of_the_chosen_level() {
    let mut ui = ui();
    let (_, full) = activity(&mut ui, 1000);
    assert!((18..=21).contains(&full), "{full}");
    ui.keys("x");
    ui.ms(5000);
    let (_, calm) = activity(&mut ui, 1000);
    assert!((7..=9).contains(&calm), "{calm}");
    ui.keys("x");
    ui.ms(5000);
    let (_, off) = activity(&mut ui, 2000);
    assert_eq!(off, 0);
    // A real change is still drawn.
    ui.keys("j");
    assert!(ui.text_in(ui.shell.hits.list).contains("Artista 0001"));
    ui.keys("x");
    assert!(activity(&mut ui, 1000).1 > 15);
}

#[test]
fn without_animations_playback_is_drawn_once_a_second() {
    let mut ui = ui();
    ui.player.deck().tone = Some((440.0, 0.5));
    ui.play();
    ui.keys("xx");
    ui.ms(5000);
    let (turns, frames) = activity(&mut ui, 1000);
    assert_eq!((turns, frames), (10, 0));
    ui.player.deck().status.position = Duration::from_secs(61);
    ui.ms(200);
    assert!(ui.screen().contains("1:01"), "{}", ui.screen());
}

#[test]
fn animations_keep_running_without_the_focus() {
    let mut ui = ui();
    ui.send(Event::FocusLost);
    assert!(activity(&mut ui, 2000).1 > 15);
    ui.send(Event::FocusGained);
    assert!(activity(&mut ui, 1000).1 > 15);
}

#[test]
fn each_visualiser_can_be_chosen() {
    let mut ui = ui();
    ui.player.deck().tone = Some((440.0, 0.5));
    ui.play();
    for expected in [Viz::Mirror, Viz::Scope, Viz::Off, Viz::Spectrum] {
        ui.keys("v");
        assert_eq!(ui.shell.state.viz, expected);
    }
}

#[test]
fn the_bar_shows_only_the_waveform_of_the_track_being_heard() {
    let mut ui = Ui::new(100, 30);
    ui.play();
    let token = ui.shell.state.status.token.unwrap();
    let wave = |token| {
        Arc::new(Waveform {
            token,
            peaks: vec![1.0; 300],
            known: 150,
        })
    };
    let bar = |ui: &Ui| ui.text_in(ui.shell.hits.progress);
    ui.player.deck().wave = Some(wave(token + 1));
    ui.ms(300);
    assert!(!bar(&ui).contains('█'), "{}", bar(&ui));
    ui.player.deck().wave = Some(wave(token));
    ui.ms(300);
    let half = usize::from(ui.shell.hits.progress.width / 2);
    let drawn = bar(&ui);
    assert_eq!(drawn.matches('█').count(), half, "{drawn}");
    assert_eq!(drawn.matches('─').count(), half, "the unknown half");
}

struct Desk {
    actions: Rc<RefCell<Vec<Action>>>,
    published: Rc<RefCell<String>>,
}

impl Remote for Desk {
    fn actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions.borrow_mut())
    }
    fn publish(&mut self, state: &State) {
        *self.published.borrow_mut() = format!("{state:?}");
    }
}

#[test]
fn remote_commands_act_like_keys_and_nothing_secret_is_published() {
    let mut ui = Ui::unstarted(WIDE.0, WIDE.1);
    let actions = Rc::new(RefCell::new(Vec::new()));
    let published = Rc::new(RefCell::new(String::new()));
    ui.shell.remote = Some(Box::new(Desk {
        actions: actions.clone(),
        published: published.clone(),
    }));
    ui.start();
    ui.play();
    let tell = |ui: &mut Ui, action| {
        actions.borrow_mut().push(action);
        ui.settle();
    };
    tell(&mut ui, Action::Pause);
    assert!(ui.screen().contains("⏸ Tema 01"), "{}", ui.screen());
    tell(&mut ui, Action::Play);
    tell(&mut ui, Action::SeekTo(Duration::from_secs(42)));
    tell(&mut ui, Action::SeekBy(-2_000_000));
    tell(&mut ui, Action::SetVolume(0.2));
    tell(&mut ui, Action::Next);
    tell(&mut ui, Action::Stop);
    for call in [
        "pause",
        "resume",
        "seek 42",
        "seek 40",
        "volume 0.20",
        "stop",
    ] {
        assert_eq!(ui.player.count(call), 1, "{call}");
    }
    assert_eq!(ui.player.count("play"), 2);
    assert!(published.borrow().contains("Tema 02"));
    assert!(!published.borrow().contains("sesame"));
    assert!(!ui.screen().contains("sesame"));
    tell(&mut ui, Action::Quit);
    assert!(ui.shell.state.quit);
}

type Saved = Rc<RefCell<Vec<Settings>>>;

fn memory(settings: Settings, still: bool) -> (Memory, Saved) {
    let saved = Saved::default();
    let sink = saved.clone();
    let memory = Memory {
        settings,
        still,
        art: None,
        about: About {
            config_file: "~/.config/tuisonic/config.toml".into(),
            server: "https://musica.example".into(),
        },
        themes: Vec::new(),
        warnings: Vec::new(),
        keys: Keymap::default(),
        save: Box::new(move |s| sink.borrow_mut().push(s.clone())),
        queue: QueueMemory::default(),
    };
    (memory, saved)
}

fn recalled(settings: Settings, still: bool) -> (Ui, Saved) {
    let mut ui = Ui::unstarted(WIDE.0, WIDE.1);
    let (memory, saved) = memory(settings, still);
    ui.shell.recall(memory);
    ui.start();
    (ui, saved)
}

fn remembered() -> Settings {
    Settings {
        volume: 0.3,
        shuffle: true,
        hide_sidebar: true,
        viz: Viz::Scope,
        motion: Motion::Reduced,
        ..Settings::default()
    }
}

#[test]
fn what_was_remembered_is_applied_and_not_saved_again() {
    let (mut ui, saved) = recalled(remembered(), false);
    ui.ms(2000);
    assert_eq!(ui.player.count("volume 0.30"), 1);
    assert!(ui.screen().contains("vol  30 %") && ui.screen().contains("⇄ mezcla"));
    assert!(!ui.screen().contains("Biblioteca"));
    assert!(saved.borrow().is_empty(), "{:?}", saved.borrow());
}

#[test]
fn a_change_is_saved_once_after_it_settles() {
    let (mut ui, saved) = recalled(remembered(), false);
    for _ in 0..5 {
        ui.key(KeyCode::Char('+'));
    }
    assert!(saved.borrow().is_empty(), "too soon");
    ui.ms(1200);
    assert_eq!(saved.borrow().len(), 1);
    assert_eq!(saved.borrow()[0].volume, 0.55);
    // Undone before it was saved: nothing to write.
    ui.keys("t");
    ui.keys("t");
    ui.ms(2000);
    assert_eq!(saved.borrow().len(), 1);
}

#[test]
fn a_forced_stillness_is_not_saved_unless_chosen() {
    let (mut ui, saved) = recalled(remembered(), true);
    assert_eq!(ui.shell.state.motion, Motion::Off);
    ui.keys("e");
    ui.ms(1200);
    assert_eq!(saved.borrow()[0].motion, Motion::Reduced);
    ui.keys("x");
    ui.ms(1200);
    assert_eq!(saved.borrow().last().unwrap().motion, Motion::Full);
}

#[test]
fn leaving_saves_at_once_even_when_the_terminal_fails() {
    for fails in [false, true] {
        let mut ui = Ui::unstarted(WIDE.0, WIDE.1);
        let (memory, saved) = memory(Settings::default(), false);
        ui.shell.recall(memory);
        let Ui {
            shell,
            mut script,
            received,
            ..
        } = ui;
        for c in ['e', 'q'] {
            let key = KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
            script.events.push_back(Event::Key(key));
        }
        if fails {
            // A read after the queue is empty fails, as a lost terminal does.
            script.events.pop_back();
            struct Lost(Script);
            impl Input for Lost {
                fn now(&self) -> Instant {
                    self.0.now
                }
                fn poll(&mut self, _: Duration) -> io::Result<bool> {
                    Ok(true)
                }
                fn read(&mut self) -> io::Result<Event> {
                    self.0.read()
                }
            }
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
            let result = shell.main_loop(&mut terminal, &received, &mut Lost(script));
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        } else {
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
            shell
                .main_loop(&mut terminal, &received, &mut script)
                .unwrap();
            assert_eq!(terminal.backend().size().unwrap().width, 80);
        }
        assert_eq!(saved.borrow().len(), 1, "fails: {fails}");
        assert!(saved.borrow()[0].hide_stage);
    }
}

/// A character of the user's and a file that is not one.
fn personal_art() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let sprites = dir.path().join("sprites");
    std::fs::create_dir(&sprites).unwrap();
    std::fs::write(sprites.join("roto.png"), "esto no es un sprite").unwrap();
    std::fs::write(sprites.join("mio.png"), png(32, [200, 200, 30])).unwrap();
    dir
}

#[test]
fn broken_personal_art_is_reported() {
    let dir = personal_art();
    let mut ui = Ui::unstarted(WIDE.0, WIDE.1);
    ui.shell = Shell::new(
        ui.library.clone(),
        ui.player.clone(),
        ui.shell.runtime.clone(),
        stage::Scenery::load(Some(dir.path()), tuisonic_domain::Lang::Es),
        ui.script.now,
    );
    ui.start();
    let messages = &ui.shell.state.toasts;
    assert!(messages.iter().any(|t| t.text.contains("roto")));
    ui.keys("m");
    assert!(ui.screen().contains('★'), "the user's own art is marked");
}

#[test]
fn the_choreography_goes_by_the_position_in_the_song() {
    let dir = tempfile::tempdir().unwrap();
    let dancer = dir.path().join("sprites/bailarina");
    std::fs::create_dir_all(&dancer).unwrap();
    let toml = "[moves.a]\n[moves.b]\n[choreo]\nsteps = [\"a x2\", \"b x2\"]\n";
    std::fs::write(dancer.join("sprite.toml"), toml).unwrap();
    let (a, b) = ([255, 1, 2], [3, 255, 4]);
    for (name, colour) in [("idle", [9, 9, 9]), ("move-a", a), ("move-b", b)] {
        std::fs::write(dancer.join(format!("{name}.png")), png(32, colour)).unwrap();
    }
    let mut ui = Ui::unstarted(WIDE.0, WIDE.1);
    let (scenery, warnings) = stage::Scenery::load(Some(dir.path()), tuisonic_domain::Lang::Es);
    assert!(warnings.is_empty(), "{warnings:?}");
    ui.shell.scenery = scenery;
    ui.start();
    ui.shell.scenery.pin([Some("bailarina"), None]);
    ui.play();
    let shows = |ui: &Ui, [r, g, b]: [u8; 3]| {
        let colour = Color::Rgb(r, g, b);
        ui.buffer().content.iter().any(|c| c.fg == colour)
    };
    // Without beats it goes at 120 bpm: a second for each half.
    for (seconds, shown, other) in [(20.4, a, b), (21.4, b, a), (20.4, a, b)] {
        ui.player.deck().status.position = Duration::from_secs_f64(seconds);
        ui.ms(200);
        assert!(shows(&ui, shown) && !shows(&ui, other), "{seconds}");
    }
}

#[test]
fn the_gallery_previews_and_cancelling_restores() {
    let (mut ui, saved) = recalled(Settings::default(), false);
    ui.keys("m");
    assert!(ui.screen().contains("Galería") && ui.screen().contains("Al azar"));
    ui.keys("j");
    ui.ms(1200);
    assert!(saved.borrow().is_empty(), "a preview is not a choice");
    ui.key(KeyCode::Esc);
    ui.ms(1200);
    assert_eq!(ui.shell.scenery.pinned(), [None, None]);
    assert!(saved.borrow().is_empty());

    ui.keys("mj");
    ui.enter();
    ui.ms(1200);
    let character = ui.shell.scenery.pinned()[0].clone().expect("chosen");
    assert_eq!(saved.borrow()[0].character.as_ref(), Some(&character));
    // Reopening starts on it; the scene tab does not touch it.
    ui.keys("m");
    assert_eq!(ui.shell.state.gallery.as_ref().unwrap().cursor[0], 1);
    ui.key(KeyCode::Tab);
    ui.keys("Gk");
    ui.enter();
    assert_eq!(ui.shell.scenery.pinned()[0].as_ref(), Some(&character));
    assert!(ui.shell.scenery.pinned()[1].is_some());
    // "At random" unpins it, and another draw keeps what is pinned.
    ui.keys("mg");
    ui.enter();
    let scene = ui.shell.scenery.pinned()[1].clone();
    ui.keys("M");
    assert_eq!(ui.shell.scenery.pinned(), [None, scene]);
}

#[test]
fn remembered_art_is_pinned_and_unknown_names_stay_random() {
    let (mut ui, _) = recalled(Settings::default(), false);
    ui.keys("mj");
    ui.enter();
    let character = ui.shell.scenery.pinned()[0].clone();
    let settings = Settings {
        character: character.clone(),
        scene: Some("no existe".into()),
        ..Settings::default()
    };
    let (mut ui, saved) = recalled(settings, false);
    assert_eq!(ui.shell.scenery.pinned(), [character, None]);
    ui.ms(2000);
    assert!(saved.borrow().is_empty(), "missing art is not forgotten");
    // Another change keeps the name, and so does looking at the gallery.
    ui.keys("mj");
    ui.key(KeyCode::Esc);
    ui.keys("+");
    ui.ms(1200);
    assert_eq!(saved.borrow()[0].scene.as_deref(), Some("no existe"));
    // Choosing "at random" for scenes does forget it.
    ui.keys("m");
    ui.key(KeyCode::Tab);
    ui.enter();
    ui.ms(1200);
    assert_eq!(saved.borrow()[1].scene, None);
}

#[test]
fn the_browse_mode_is_toggled_and_saved() {
    let (mut ui, saved) = recalled(Settings::default(), false);
    ui.settle();
    ui.keys("B");
    ui.settle();
    let screen = ui.screen();
    assert!(screen.contains("Navegar por carpetas"), "{screen}");
    assert!(screen.contains("1 Carpetas") && screen.contains("Carpeta/"));
    ui.ms(1200);
    assert_eq!(
        saved.borrow().last().map(|s| (s.browse, s.chosen_browse)),
        Some((Browse::Folders, Some(Browse::Folders)))
    );

    ui.keys("B");
    ui.settle();
    assert!(ui.screen().contains("Artista 0000"), "{}", ui.screen());
    ui.ms(1200);
    assert_eq!(saved.borrow().last().map(|s| s.browse), Some(Browse::Tags));
}

#[test]
fn a_folder_is_entered_played_and_left() {
    let settings = Settings {
        browse: Browse::Folders,
        ..Settings::default()
    };
    let (mut ui, _) = recalled(settings, false);
    ui.settle();
    ui.key(KeyCode::Enter);
    ui.settle();
    assert_eq!(ui.library.asked("index m0"), 1);
    assert_eq!(ui.library.asked("directory d0"), 1);
    let screen = ui.screen();
    assert!(screen.contains("Carpetas › Carpeta"), "{screen}");
    ui.key(KeyCode::Enter);
    ui.settle();
    assert_eq!(ui.player.count("play "), 1);
    ui.key(KeyCode::Backspace);
    ui.settle();
    assert!(ui.screen().contains("Carpeta/"), "{}", ui.screen());
}

/// Starts browsing by folders on a server with `roots` music folders.
fn by_folders(roots: u32) -> Ui {
    let settings = Settings {
        browse: Browse::Folders,
        ..Settings::default()
    };
    let mut ui = Ui::unstarted(WIDE.0, WIDE.1);
    ui.library.set().roots = roots;
    ui.shell.recall(memory(settings, false).0);
    ui.start();
    ui.settle();
    ui
}

#[test]
fn the_roots_are_listed_only_when_there_are_several() {
    let ui = by_folders(1);
    assert_eq!(ui.library.asked("index m0"), 1);
    assert!(ui.screen().contains("Carpeta/"), "{}", ui.screen());

    let ui = by_folders(2);
    assert_eq!(ui.library.asked("index"), 2);
    let screen = ui.screen();
    // Two roots of the same name are two switches; the folder both answer with
    // is listed once.
    assert_eq!(screen.matches("[x] Música").count(), 2, "{screen}");
    assert_eq!(screen.matches("Carpeta/").count(), 1, "{screen}");
}

fn named(id: &str) -> Folder {
    Folder {
        id: FolderId(id.into()),
        name: id.into(),
        artist: None,
        cover: None,
        mark: Default::default(),
    }
}

/// What a root holds: these folders, and a loose song for each number.
fn contents(folders: &[&str], songs: &[u32]) -> Directory {
    Directory {
        folders: folders.iter().map(|n| named(n)).collect(),
        songs: songs.iter().map(|n| song(*n)).collect(),
        ..Default::default()
    }
    .grouped()
}

/// Two roots with contents of their own, browsed by folders.
fn two_roots() -> Ui {
    let settings = Settings {
        browse: Browse::Folders,
        ..Settings::default()
    };
    let mut ui = Ui::unstarted(WIDE.0, WIDE.1);
    ui.library.set().roots = 2;
    ui.library.set().tree.extend([
        ("root m0".into(), contents(&["delta", "Bravo"], &[2])),
        ("root m1".into(), contents(&["charlie", "alfa"], &[1])),
    ]);
    ui.shell.recall(memory(settings, false).0);
    ui.start();
    ui.settle();
    ui
}

/// The names of the folders and songs listed, in order.
fn listed(ui: &Ui) -> Vec<String> {
    let Some(tuisonic_app::Load::Ready(items)) = ui.shell.state.page().map(|p| &p.content) else {
        panic!("nothing on screen");
    };
    (0..items.len())
        .filter_map(|i| match items.row(i)? {
            tuisonic_app::Row::Folder(f) => Some(f.name.clone()),
            tuisonic_app::Row::Song(s) => Some(s.id.0.clone()),
            _ => None,
        })
        .collect()
}

/// A click on the `n`th row of the list, without waiting after the last one.
fn click_row(ui: &mut Ui, n: u16) {
    let list = ui.shell.hits.list;
    ui.send(Event::Mouse(crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: list.x + 2,
        row: list.y + n,
        modifiers: KeyModifiers::NONE,
    }));
    ui.settle();
}

#[test]
fn the_shown_roots_are_merged_by_name() {
    let ui = two_roots();
    assert_eq!(
        listed(&ui),
        ["alfa", "Bravo", "charlie", "delta", "s1", "s2"]
    );
}

#[test]
fn every_click_on_a_switch_toggles_it() {
    let mut ui = two_roots();
    click_row(&mut ui, 1);
    assert!(ui.screen().contains("[ ] Música"), "{}", ui.screen());
    assert_eq!(listed(&ui), ["Bravo", "delta", "s2"]);
    assert!(ui.shell.state.settings_panel.is_none());
    // A second click right away is another toggle, not an opening.
    click_row(&mut ui, 1);
    assert!(!ui.screen().contains("[ ] Música"), "{}", ui.screen());
    assert_eq!(listed(&ui).len(), 6);
    assert_eq!(ui.shell.state.page().map(|p| p.cursor), Some(1));
}

#[test]
fn a_failed_reload_is_told_under_the_switches() {
    let mut ui = two_roots();
    ui.library.set().error = Some(SourceError::Auth);
    click_row(&mut ui, 0);
    let screen = ui.screen();
    assert!(
        screen.contains("[ ] Música") && screen.contains('✖'),
        "{screen}"
    );
    // Entering the note asks again.
    ui.library.set().error = None;
    ui.keys("G");
    ui.enter();
    assert_eq!(listed(&ui), ["alfa", "charlie", "s1"]);
}

#[test]
fn a_server_that_ignores_the_root_shows_nothing_of_a_hidden_one() {
    let mut ui = by_folders(2);
    // The cursor starts on the contents, under the switches.
    ui.keys("g");
    ui.enter();
    assert!(ui.screen().contains("[ ] Música"), "{}", ui.screen());
    assert!(!ui.screen().contains("Carpeta/"), "{}", ui.screen());
}

#[test]
fn a_folder_is_queued_with_its_subfolders_in_order() {
    let folder = |id: &str| Folder {
        id: FolderId(id.into()),
        name: id.into(),
        artist: None,
        cover: None,
        mark: Default::default(),
    };
    let holding = |n: u32, folders: Vec<Folder>| Directory {
        folders,
        songs: vec![song(n)],
        ..Default::default()
    };
    let mut ui = by_folders(1);
    ui.library.set().tree.extend([
        ("d0".into(), holding(10, vec![folder("a"), folder("b")])),
        ("a".into(), holding(11, vec![folder("a1")])),
        ("a1".into(), holding(12, Vec::new())),
        ("b".into(), holding(13, Vec::new())),
    ]);
    ui.keys("a");
    ui.settle();
    let entries = &ui.shell.state.queue.entries;
    let queued: Vec<_> = entries.iter().map(|e| e.song.id.0.as_str()).collect();
    assert_eq!(queued, ["s10", "s11", "s12", "s13"]);
}

/// Whether the screen is painted with the background and text of `theme`.
fn painted(ui: &Ui, theme: crate::theme::Theme) -> bool {
    let cells = &ui.buffer().content;
    cells.iter().any(|c| c.bg == theme.bg) && cells.iter().any(|c| c.fg == theme.fg)
}

#[test]
fn the_new_themes_colour_the_screen() {
    use crate::theme::{HIGH_CONTRAST, LATTE, MOCHA};
    for (name, theme) in [("latte", LATTE), ("high-contrast", HIGH_CONTRAST)] {
        let settings = Settings {
            theme: Some(name.into()),
            ..Settings::default()
        };
        let (mut ui, saved) = recalled(settings, false);
        ui.play();
        assert!(painted(&ui, theme) && !painted(&ui, MOCHA), "{name}");
        ui.keys("o");
        assert!(ui.screen().contains(name), "{}", ui.screen());
        assert!(painted(&ui, theme), "{name}");
        assert!(ui.shell.state.toasts.is_empty());
        ui.ms(2000);
        assert!(
            saved
                .borrow()
                .iter()
                .all(|s| s.theme.as_deref() == Some(name))
        );
    }
}

#[test]
fn replaygain_is_changed_from_the_panel_without_touching_the_volume() {
    let (mut ui, saved) = recalled(Settings::default(), false);
    assert_eq!(ui.player.count("replaygain off"), 1);
    ui.keys("o");
    let row = Setting::ALL
        .iter()
        .position(|s| *s == Setting::ReplayGain)
        .unwrap();
    for _ in 0..row {
        ui.key(KeyCode::Down);
    }
    for (mode, shown) in [("track", "por tema"), ("album", "por álbum")] {
        ui.enter();
        assert_eq!(ui.player.count(&format!("replaygain {mode}")), 1);
        assert!(ui.screen().contains(shown), "{}", ui.screen());
    }
    ui.ms(1200);
    let last = saved.borrow().last().unwrap().clone();
    assert_eq!(last.chosen_replaygain.map(|m| m.name()), Some("album"));
    assert_eq!(ui.player.count("volume"), 1, "only the recalled one");
    ui.enter();
    assert_eq!(ui.player.count("replaygain off"), 2);
}

#[test]
fn the_theme_is_changed_from_the_panel_and_saved() {
    let (mut ui, saved) = recalled(Settings::default(), false);
    ui.keys("o");
    // The theme is the last of the settings.
    for _ in 1..Setting::ALL.len() {
        ui.key(KeyCode::Down);
    }
    assert!(painted(&ui, crate::theme::MOCHA));
    ui.enter();
    assert!(painted(&ui, crate::theme::LATTE), "{}", ui.screen());
    ui.ms(1200);
    assert_eq!(
        saved.borrow().last().unwrap().theme.as_deref(),
        Some("latte")
    );
    ui.keys(" ");
    assert!(painted(&ui, crate::theme::HIGH_CONTRAST));
}

#[test]
fn user_themes_are_used_and_problems_are_told() {
    let spec = ThemeSpec {
        name: "mía".into(),
        bg: [1, 2, 3],
        panel: [4, 5, 6],
        fg: [7, 8, 9],
        dim: [10, 11, 12],
        error: [13, 14, 15],
        accent: [16, 17, 18],
    };
    for (name, bg, warned) in [
        ("mía", Color::Rgb(1, 2, 3), false),
        ("perdido", crate::theme::MOCHA.bg, true),
    ] {
        let settings = Settings {
            theme: Some(name.into()),
            ..Settings::default()
        };
        let (mut memory, saved) = memory(settings, false);
        memory.themes = vec![spec.clone()];
        memory.warnings = vec!["archivo roto".into()];
        let mut ui = Ui::unstarted(WIDE.0, WIDE.1);
        ui.shell.recall(memory);
        ui.start();
        let screen = ui.screen();
        assert!(screen.contains("archivo roto"), "{screen}");
        assert_eq!(screen.contains("«perdido»"), warned, "{screen}");
        assert!(ui.buffer().content.iter().any(|c| c.bg == bg));
        // A name that is missing for now is not overwritten.
        ui.ms(2000);
        assert!(saved.borrow().is_empty());
    }
}

#[test]
fn settings_changes_are_saved_and_browse_only_when_chosen() {
    let (mut ui, saved) = recalled(Settings::default(), true);
    ui.keys("o");
    let screen = ui.screen();
    for fact in ["config.toml", "https://musica.example", "español"] {
        assert!(screen.contains(fact), "{fact}: {screen}");
    }
    // Space changes the row and does not touch playback.
    ui.keys(" ");
    ui.ms(1200);
    assert_eq!(saved.borrow()[0].volume, 0.1);
    assert_eq!(saved.borrow()[0].chosen_browse, None);
    assert_eq!(ui.player.count("play"), 0);

    // The animations row replaces the level forced from outside.
    for _ in 0..10 {
        ui.key(KeyCode::Down);
    }
    ui.enter();
    ui.ms(1200);
    assert_eq!(saved.borrow().last().unwrap().motion, Motion::Full);

    for _ in 0..3 {
        ui.key(KeyCode::Down);
    }
    ui.enter();
    ui.ms(1200);
    assert_eq!(
        saved.borrow().last().unwrap().chosen_browse,
        Some(Browse::Folders)
    );
    assert_eq!(ui.shell.state.settings_panel, Some(13), "stays open");
    ui.key(KeyCode::Esc);
    assert_eq!(ui.shell.state.settings_panel, None);
}

#[test]
fn a_scene_chosen_by_position_is_pinned() {
    let mut ui = Ui::new(WIDE.0, WIDE.1);
    let scenes = ui.shell.state.scenes.clone();
    let last = scenes.len() - 1;
    ui.shell.dispatch(Msg::Action(Action::SetScene(last)));
    assert_eq!(ui.shell.scenery.pinned()[1].as_ref(), Some(&scenes[last]));
    assert_eq!(ui.shell.state.scene_shown.as_ref(), Some(&scenes[last]));
}

#[test]
fn the_scene_shown_is_the_one_drawn() {
    let (mut ui, _) = recalled(Settings::default(), false);
    let scenes = ui.shell.state.scenes.clone();
    let last = scenes.len() - 1;
    let shown = |ui: &Ui| ui.shell.state.scene_shown.clone();
    assert!(
        shown(&ui).is_some_and(|s| scenes.contains(&s)),
        "random at start"
    );

    // A preview is on screen, not a choice.
    ui.keys("m");
    ui.key(KeyCode::Tab);
    ui.keys("j");
    ui.ms(1200);
    assert_eq!(shown(&ui), None);
    ui.key(KeyCode::Esc);
    assert!(shown(&ui).is_some_and(|s| scenes.contains(&s)), "restored");

    // Chosen by position, then back to random from the gallery.
    ui.shell.dispatch(Msg::Action(Action::SetScene(last)));
    assert_eq!(shown(&ui), Some(scenes[last].clone()));
    ui.keys("m");
    ui.key(KeyCode::Tab);
    ui.keys("g");
    ui.enter();
    assert_eq!(ui.shell.scenery.pinned()[1], None);
    assert!(
        shown(&ui).is_some_and(|s| scenes.contains(&s)),
        "random again"
    );

    // Remembered scenes are on stage from the start.
    let settings = Settings {
        scene: Some(scenes[last].clone()),
        ..Settings::default()
    };
    let (ui, _) = recalled(settings, false);
    assert_eq!(shown(&ui), Some(scenes[last].clone()));
}
