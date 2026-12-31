//! The command palette and the configured keys, in the running interface.

use std::collections::BTreeMap;

use rusonic_cli_app::{Action, Section};
use rusonic_cli_domain::Lang;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

use super::*;

fn mouse(ui: &mut Ui, kind: MouseEventKind, at: Position) {
    ui.send(Event::Mouse(MouseEvent {
        kind,
        column: at.x,
        row: at.y,
        modifiers: KeyModifiers::NONE,
    }));
}

fn ctrl(ui: &mut Ui, c: char) {
    ui.send(Event::Key(KeyEvent::new(
        KeyCode::Char(c),
        KeyModifiers::CONTROL,
    )));
}

/// Opens the palette, types `query` and waits.
fn ask(ui: &mut Ui, query: &str) {
    ctrl(ui, 'p');
    ui.keys(query);
}

fn keymap(table: &[(&str, &[&str])]) -> Keymap {
    let table: BTreeMap<_, _> = table
        .iter()
        .map(|(action, keys)| {
            let keys = keys.iter().map(|k| (*k).to_owned()).collect();
            ((*action).to_owned(), keys)
        })
        .collect();
    Keymap::new(&table).unwrap()
}

/// The names listed now, in order.
fn listed(ui: &Ui) -> Vec<String> {
    ui.shell.commands().into_iter().map(|e| e.name).collect()
}

fn click(ui: &mut Ui, at: Position) {
    mouse(ui, MouseEventKind::Down(MouseButton::Left), at);
}

#[test]
fn it_fits_and_closes_at_every_width() {
    for (w, h) in [(60, 15), (80, 24), (140, 40)] {
        let mut ui = Ui::new(w, h);
        ctrl(&mut ui, 'p');
        let popup = ui.shell.hits.palette;
        assert!(popup.right() <= w && popup.bottom() <= h, "{popup:?}");
        let shown = ui.text_in(popup);
        assert!(
            shown.contains("Comandos — Enter ejecuta · Esc cierra"),
            "{shown}"
        );
        assert!(shown.contains("Subir") && shown.contains("k ↑"), "{shown}");
        // A box with its borders, whole.
        assert_eq!(shown.matches(['╭', '╮', '╰', '╯']).count(), 4, "{shown}");
        for line in shown.lines().skip(1).take(usize::from(popup.height) - 2) {
            assert!(line.starts_with('│') && line.ends_with('│'), "{shown}");
        }
        ui.key(KeyCode::Esc);
        assert!(!ui.screen().contains("Comandos —"), "{}", ui.screen());
        assert!(ui.shell.palette.is_none() && !ui.shell.state.quit);
    }
}

#[test]
fn typing_filters_and_enter_does_what_the_key_does() {
    let mut ui = Ui::new(80, 24);
    ask(&mut ui, "mezc");
    assert_eq!(listed(&ui), ["Mezcla"]);
    ui.enter();
    assert!(ui.shell.palette.is_none() && ui.shell.state.queue.shuffle);
    ask(&mut ui, "zzzz");
    assert!(ui.screen().contains("Sin resultados"), "{}", ui.screen());
    ui.enter();
    assert!(ui.shell.palette.is_some(), "nothing to run");
    // The shortcut closes it again.
    ctrl(&mut ui, 'p');
    assert!(ui.shell.palette.is_none());
}

#[test]
fn it_goes_to_sections_themes_and_scenes() {
    let mut ui = Ui::new(160, 45);
    ask(&mut ui, "seccion playlists");
    ui.enter();
    assert_eq!(ui.shell.state.section, Section::Playlists);
    ask(&mut ui, "tema latte");
    ui.enter();
    assert_eq!(ui.shell.state.theme_name(), "latte");
    let scene = ui.shell.scenery.titles(stage::KINDS[1])[1].clone();
    ask(&mut ui, &scene);
    assert_eq!(listed(&ui)[0], format!("Escena: {scene}"));
    ui.enter();
    assert_eq!(
        ui.shell.state.scene_shown.as_deref(),
        Some(ui.shell.state.scenes[1].as_str())
    );
}

#[test]
fn only_what_can_be_done_now_is_listed() {
    let mut ui = Ui::new(160, 45);
    ctrl(&mut ui, 'p');
    let names = listed(&ui);
    // Nothing queued, stopped and on the list of artists.
    for name in [
        "Siguiente",
        "Pausar / seguir",
        "Avanzar 10 s",
        "Quitar de la cola",
        "Encolar al final",
        "Escanear biblioteca vacía",
        "Paleta de comandos",
    ] {
        assert!(!names.iter().any(|n| n == name), "{name}: {names:?}");
    }
    ui.key(KeyCode::Esc);
    ui.play();
    ctrl(&mut ui, 'p');
    let names = listed(&ui);
    for name in ["Siguiente", "Avanzar 10 s", "Encolar al final"] {
        assert!(names.iter().any(|n| n == name), "{name}: {names:?}");
    }
    ui.key(KeyCode::Esc);
    ui.keys("5");
    ctrl(&mut ui, 'p');
    assert!(listed(&ui).iter().any(|n| n == "Quitar de la cola"));
    ui.key(KeyCode::Esc);

    // Ambient mode: no list, no sections.
    ui.keys("b");
    ctrl(&mut ui, 'p');
    let names = listed(&ui);
    assert!(names.iter().any(|n| n == "Modo ambiente"), "{names:?}");
    assert!(names.iter().any(|n| n.starts_with("Escena: ")));
    for name in ["Subir", "Buscar", "Sección: Cola"] {
        assert!(!names.iter().any(|n| n == name), "{name}: {names:?}");
    }
    ui.key(KeyCode::Esc);
    ui.keys("bF");
    ctrl(&mut ui, 'p');
    let names = listed(&ui);
    assert!(names.iter().any(|n| n == "Sección: Cola"), "{names:?}");
    assert!(!names.iter().any(|n| n == "Buscar"), "{names:?}");
    ui.key(KeyCode::Esc);

    // Without a stage there is no scene to see.
    ui.keys("Fe");
    ctrl(&mut ui, 'p');
    let names = listed(&ui);
    assert!(
        !names.iter().any(|n| n.starts_with("Escena: ")),
        "{names:?}"
    );
    assert!(!names.iter().any(|n| n == "Otro arte al azar"));
}

#[test]
fn it_closes_the_panels_and_is_not_for_the_search_box() {
    let mut ui = Ui::new(100, 30);
    for key in ["o", "m"] {
        ui.keys(key);
        ctrl(&mut ui, 'p');
        let state = &ui.shell.state;
        assert!(state.settings_panel.is_none() && state.gallery.is_none());
        assert!(ui.shell.palette.is_some(), "{key}");
        ui.key(KeyCode::Esc);
    }
    ui.keys("/");
    ctrl(&mut ui, 'p');
    assert!(ui.shell.palette.is_none() && ui.shell.state.typing);
}

#[test]
fn the_mouse_picks_scrolls_and_closes() {
    let mut ui = Ui::new(60, 15);
    ctrl(&mut ui, 'p');
    let rows = ui.shell.hits.palette_rows;
    let inside = Position::new(rows.x + 1, rows.y);
    for _ in 0..30 {
        mouse(&mut ui, MouseEventKind::ScrollDown, inside);
    }
    assert!(ui.shell.hits.palette_scroll > 0);
    mouse(&mut ui, MouseEventKind::ScrollUp, inside);
    mouse(&mut ui, MouseEventKind::Moved, inside);
    // The title bar of the box does nothing.
    let popup = ui.shell.hits.palette;
    click(&mut ui, Position::new(popup.x + 2, popup.y));
    assert!(ui.shell.palette.is_some());
    click(&mut ui, Position::new(0, 0));
    assert!(ui.shell.palette.is_none());

    ask(&mut ui, "mezcla");
    let rows = ui.shell.hits.palette_rows;
    // An empty row does nothing.
    click(&mut ui, Position::new(rows.x + 1, rows.y + 1));
    assert!(ui.shell.palette.is_some());
    click(&mut ui, Position::new(rows.x + 1, rows.y));
    assert!(ui.shell.palette.is_none() && ui.shell.state.queue.shuffle);
}

#[test]
fn ctrl_c_and_the_quit_shortcut_work_inside_it() {
    let mut ui = Ui::new(80, 24);
    ctrl(&mut ui, 'p');
    ctrl(&mut ui, 'c');
    assert!(ui.shell.state.quit);

    let mut ui = Ui::unstarted(80, 24);
    ui.shell.keys = keymap(&[("quit", &["Ctrl+q"]), ("command_palette", &["F1"])]);
    ui.start();
    ui.key(KeyCode::F(1));
    ui.key(KeyCode::F(1));
    assert!(ui.shell.palette.is_none());
    ui.key(KeyCode::F(1));
    ctrl(&mut ui, 'q');
    assert!(ui.shell.state.quit);
}

#[test]
fn every_keyboard_action_is_offered_somewhere() {
    let mut ui = Ui::new(160, 45);
    let mut offered: Vec<Action> = Vec::new();
    let mut collect = |ui: &mut Ui| {
        ctrl(ui, 'p');
        offered.extend(ui.shell.commands().into_iter().map(|e| e.action));
        ui.key(KeyCode::Esc);
    };
    ui.play();
    collect(&mut ui);
    ui.keys("5");
    collect(&mut ui);
    // The list of lists, then the middle of an open one.
    ui.keys("4");
    collect(&mut ui);
    ui.enter();
    ui.keys("j");
    collect(&mut ui);
    ui.library.set().artists = 0;
    ui.library.set().albums = 0;
    ui.keys("2");
    collect(&mut ui);
    for bound in Keymap::default().bound() {
        let action = bound.binding.action;
        if action != Action::CommandPalette {
            assert!(offered.contains(&action), "{action:?}");
        }
    }
    assert!(offered.contains(&Action::SetTheme(0)));
    assert!(offered.contains(&Action::SetScene(0)));
}

#[test]
fn every_text_names_the_configured_keys() {
    let mut ui = Ui::unstarted(160, 45);
    ui.shell.keys = keymap(&[
        ("help", &["F1"]),
        ("enter", &["F2"]),
        ("back", &["F3"]),
        ("append", &["F4"]),
        ("settings", &["F5"]),
        ("go_artists", &["F9"]),
        ("go_albums", &["Ctrl+Alt+a"]),
        ("go_queue", &[]),
    ]);
    ui.start();
    let screen = ui.screen();
    assert!(screen.contains("F1 ayuda"), "{screen}");
    assert!(screen.contains("▸ F9 Artistas"), "{screen}");
    // Too long for the panel, and none: both leave the name whole.
    assert!(screen.contains("    Álbumes"), "{screen}");
    assert!(screen.contains("    Cola"), "{screen}");
    // The old key does nothing; the new one does.
    ui.keys("?");
    assert!(!ui.shell.state.help);
    ui.key(KeyCode::F(1));
    let help = ui.screen();
    assert!(help.contains("F1        Ayuda"), "{help}");
    assert!(help.contains("—         Cola"), "{help}");
    ui.key(KeyCode::F(1));
    assert!(!ui.shell.state.help);
    ui.key(KeyCode::F(5));
    ui.settle();
    assert!(
        ui.screen().contains("Ajustes — F2 cambia · F3 cierra"),
        "{}",
        ui.screen()
    );
    ui.key(KeyCode::F(3));
    assert!(ui.shell.state.settings_panel.is_none());
    ui.keys("m");
    assert!(
        ui.screen()
            .contains("Galería — F2 elige · Tab cambia · F3 cierra")
    );
    ui.key(KeyCode::F(3));
    ui.keys("F");
    assert!(ui.screen().contains("Reproduciendo — F3 cierra"));
    ui.key(KeyCode::F(3));
    ui.keys("3");
    ctrl(&mut ui, 'p');
    let palette = ui.screen();
    assert!(palette.contains("Comandos — F2 ejecuta"), "{palette}");
    ui.paste("encolar");
    assert!(ui.text_in(ui.shell.hits.palette).contains("F4"));
}

#[test]
fn the_empty_library_names_the_configured_keys() {
    let mut ui = Ui::unstarted(100, 30);
    ui.shell.state.lang = Lang::En;
    ui.shell.keys = keymap(&[
        ("scan_library", &["F6"]),
        ("enter", &["F2"]),
        ("back", &["F3"]),
        ("help", &[]),
    ]);
    ui.library.set().artists = 0;
    ui.start();
    let screen = ui.screen();
    assert!(screen.contains("[ Scan library (F6) ]"), "{screen}");
    assert!(!screen.contains("help"), "{screen}");
    ui.key(KeyCode::F(6));
    let question = ui.screen();
    assert!(question.contains("[ Scan (F2) ]"), "{question}");
    assert!(question.contains("[ Cancel (F3) ]"), "{question}");
}
