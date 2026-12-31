//! The empty library and its scan, on screen.

use rusonic_cli_app::{Scan, Settings};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

use super::*;

/// An interface over a library with nothing in it.
fn empty(width: u16, height: u16) -> Ui {
    let mut ui = Ui::unstarted(width, height);
    ui.library.set().artists = 0;
    ui.start();
    ui
}

fn status(scanning: bool, count: u64) -> Result<ScanStatus, SourceError> {
    Ok(ScanStatus { scanning, count })
}

fn click(ui: &mut Ui, at: Position) {
    ui.send(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: at.x,
        row: at.y,
        modifiers: KeyModifiers::NONE,
    }));
}

fn asking(ui: &Ui) -> bool {
    ui.shell.state.scan == Some(Scan::Asking)
}

#[test]
fn a_scan_is_confirmed_followed_and_the_library_shown() {
    let mut ui = empty(100, 30);
    let screen = ui.screen();
    assert!(screen.contains("La biblioteca está vacía"), "{screen}");
    assert!(screen.contains("[ Escanear biblioteca (S) ]"), "{screen}");

    ui.keys("S");
    assert!(
        ui.screen()
            .contains("¿Escanear la biblioteca en el servidor?")
    );
    ui.ms(5_000);
    assert_eq!(ui.library.asked("start scan"), 0);
    ui.key(KeyCode::Esc);
    assert!(!ui.screen().contains("¿Escanear"));
    assert_eq!(ui.library.asked("start scan"), 0);

    ui.library
        .set()
        .scan
        .extend([status(true, 7), status(true, 25), status(false, 40)]);
    ui.keys("S");
    ui.enter();
    assert_eq!(ui.library.asked("start scan"), 1);
    assert!(ui.screen().contains("Escaneando… 7 elementos"));
    assert!(!ui.screen().contains("[ Escanear biblioteca"));
    // The progress follows the user elsewhere.
    ui.keys("5");
    assert!(ui.screen().contains("Escaneando…"), "{}", ui.screen());
    ui.keys("1");
    ui.library.set().artists = 3;
    let asked = ui.library.asked("artists");
    ui.ms(3_000);
    ui.settle();
    assert_eq!(ui.library.asked("scan status"), 2);
    assert_eq!(ui.library.asked("artists"), asked + 1);
    let screen = ui.screen();
    assert!(screen.contains("Artista 0000"), "{screen}");
    assert!(
        screen.contains("Escaneo terminado: 40 elementos"),
        "{screen}"
    );
}

#[test]
fn the_mouse_asks_and_answers_but_a_double_click_does_not_confirm() {
    let mut ui = empty(100, 30);
    let button = ui.find("[ Escanear biblioteca");
    click(&mut ui, button);
    assert!(asking(&ui));
    // Clicks inside the box that answer nothing.
    let title = ui.find("¿Escanear");
    click(&mut ui, title);
    assert!(asking(&ui));
    let no = ui.find("[ Cancelar");
    click(&mut ui, no);
    assert!(!asking(&ui));

    ui.ms(600);
    click(&mut ui, button);
    click(&mut ui, Position::new(0, 0));
    assert!(!asking(&ui));

    ui.ms(600);
    click(&mut ui, button);
    let yes = ui.find("[ Escanear (Enter)");
    click(&mut ui, yes);
    ui.settle();
    assert_eq!(ui.library.asked("start scan"), 1);
}

#[test]
fn the_second_click_of_a_double_click_is_ignored() {
    let mut ui = empty(100, 30);
    ui.keys("S");
    let yes = ui.find("[ Escanear (Enter)");
    ui.key(KeyCode::Esc);
    let button = ui.find("[ Escanear biblioteca");
    // The answer of the question may sit where the first click was.
    ui.shell.last_click = Some((yes, ui.script.now));
    click(&mut ui, button);
    ui.shell.last_click = Some((yes, ui.script.now));
    click(&mut ui, yes);
    assert!(asking(&ui));
    assert_eq!(ui.library.asked("start scan"), 0);
}

#[test]
fn a_user_without_permission_is_told() {
    let mut ui = empty(100, 30);
    ui.library.set().scan.push_back(Err(SourceError::Forbidden));
    ui.keys("S");
    ui.enter();
    let screen = ui.screen();
    assert!(
        screen.contains("No se pudo escanear: tu usuario no tiene permiso"),
        "{screen}"
    );
    // The offer is there again.
    assert!(screen.contains("[ Escanear biblioteca"), "{screen}");
}

#[test]
fn hidden_folders_are_told_apart_from_an_empty_library() {
    let mut ui = Ui::unstarted(100, 30);
    ui.library.set().artists = 0;
    let mut settings = Settings::default();
    settings.hidden_folders.insert("m0".into());
    ui.shell.state.apply(&settings);
    ui.start();
    let screen = ui.screen();
    assert!(screen.contains("carpetas visibles"), "{screen}");
    assert!(!screen.contains("[ Escanear"), "{screen}");
    ui.keys("S");
    assert!(!asking(&ui));
}

#[test]
fn the_question_fits_a_small_terminal_in_english() {
    let mut ui = Ui::unstarted(60, 15);
    ui.library.set().artists = 0;
    ui.shell.state.lang = rusonic_cli_domain::Lang::En;
    ui.start();
    assert!(ui.screen().contains("The library is empty"));
    ui.keys("S");
    let screen = ui.screen();
    assert!(
        screen.contains("Scan the library on the server?"),
        "{screen}"
    );
    assert!(screen.contains("[ Scan (Enter) ]"), "{screen}");
    assert!(screen.contains("[ Cancel (Esc) ]"), "{screen}");
}
