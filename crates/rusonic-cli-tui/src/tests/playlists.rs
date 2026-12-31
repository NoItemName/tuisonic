//! Editing playlists in the running interface.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use rusonic_cli_app::Dialog;

use super::*;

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

fn click(ui: &mut Ui, at: Position) {
    mouse(ui, MouseEventKind::Down(MouseButton::Left), at);
}

fn dialog(ui: &Ui) -> String {
    assert!(ui.shell.state.dialog.is_some(), "{}", ui.screen());
    ui.text_in(ui.shell.hits.dialog)
}

fn wrote(ui: &Ui) -> usize {
    ui.library.asked("write") + ui.library.asked("create")
}

#[test]
fn a_name_is_typed_with_any_letter() {
    let mut ui = Ui::new(100, 30);
    ui.keys("N");
    assert!(dialog(&ui).contains("Lista nueva"), "{}", ui.screen());
    // Keys that mean something elsewhere, `q` among them.
    ui.keys("quiz /?");
    ui.key(KeyCode::Backspace);
    // Neither an unbound key nor a shortcut types anything.
    ui.key(KeyCode::F(5));
    ui.send(Event::Key(KeyEvent::new(
        KeyCode::Char('p'),
        KeyModifiers::CONTROL,
    )));
    assert!(dialog(&ui).contains("quiz /█"), "{}", ui.screen());
    assert!(!ui.shell.state.quit);
    ui.enter();
    assert_eq!(ui.library.asked("create quiz / 0"), 1);
    assert!(ui.screen().contains("Lista creada"), "{}", ui.screen());

    ui.keys("N");
    // The end of a long name stays in view.
    ui.keys(&format!("{}fin", "x".repeat(80)));
    assert!(dialog(&ui).contains("fin█"), "{}", ui.screen());
    ui.key(KeyCode::Esc);
    assert!(ui.shell.state.dialog.is_none());

    ui.keys("N");
    ui.send(Event::Key(KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
    )));
    assert!(ui.shell.state.quit);
}

#[test]
fn deleting_asks_naming_the_list_and_no_is_highlighted() {
    let mut ui = Ui::new(100, 30);
    ui.keys("4D");
    let shown = dialog(&ui);
    assert!(shown.contains("«Domingo»"), "{shown}");
    ui.enter();
    assert_eq!(wrote(&ui), 0);
    assert!(ui.shell.state.dialog.is_none());

    // The mouse: "no", outside, and then "yes".
    ui.keys("D");
    let no = ui.find("[ No, conservarla ]");
    click(&mut ui, no);
    assert!(ui.shell.state.dialog.is_none());
    ui.keys("D");
    click(&mut ui, Position::new(0, 0));
    assert!(ui.shell.state.dialog.is_none());
    ui.keys("D");
    // Inside, but not on an answer; a right click neither.
    let inside = ui.shell.hits.dialog;
    click(&mut ui, Position::new(inside.x, inside.y));
    mouse(
        &mut ui,
        MouseEventKind::Down(MouseButton::Right),
        Position::new(inside.x + 1, inside.y + 1),
    );
    mouse(&mut ui, MouseEventKind::ScrollUp, Position::new(1, 1));
    assert!(matches!(
        ui.shell.state.dialog,
        Some(Dialog::Delete { yes: true, .. })
    ));
    mouse(&mut ui, MouseEventKind::ScrollDown, Position::new(1, 1));
    assert_eq!(wrote(&ui), 0);
    let yes = ui.find("[ Sí, borrarla ]");
    click(&mut ui, yes);
    assert_eq!(ui.library.asked("write Delete"), 1);
}

#[test]
fn the_picker_lists_the_playlists_and_takes_a_click() {
    let mut ui = Ui::new(100, 30);
    ui.keys("3P");
    let shown = dialog(&ui);
    assert!(
        shown.contains("Lista nueva…") && shown.contains("Domingo (3)"),
        "{shown}"
    );
    let at = ui.find("Domingo (3)");
    click(&mut ui, at);
    assert_eq!(ui.library.asked("write Add"), 1);
    assert!(
        ui.screen().contains("1 tema(s) agregados"),
        "{}",
        ui.screen()
    );
}

#[test]
fn the_keys_and_the_menu_edit_the_open_list() {
    let mut ui = Ui::new(120, 40);
    ui.keys("4");
    ui.enter();
    ui.keys("J");
    assert_eq!(ui.library.asked("write Move"), 1);
    ui.keys("X");
    assert_eq!(ui.library.asked("write Remove"), 1);
    ui.keys("E2");
    ui.enter();
    assert_eq!(ui.library.asked("write Rename"), 1);
    ui.keys("i");
    let menu = ui.text_in(ui.shell.hits.menu);
    for text in ["Agregar a una lista…", "Quitar de la lista", "Bajar"] {
        assert!(menu.contains(text), "{menu}");
    }
    // A key of the menu acts on its row.
    ui.keys("X");
    assert_eq!(ui.library.asked("write Remove"), 2);
    // Right click does not open the menu over a question.
    ui.keys("D");
    let row = Position::new(ui.shell.hits.list.x + 2, ui.shell.hits.list.y);
    mouse(&mut ui, MouseEventKind::Down(MouseButton::Right), row);
    assert!(ui.shell.state.menu.is_none());
}

#[test]
fn the_dialogs_fit_the_smallest_terminal() {
    let mut ui = Ui::new(60, 15);
    ui.keys("3Q");
    assert!(ui.shell.state.dialog.is_none(), "the queue is empty");
    ui.keys("P");
    assert!(dialog(&ui).contains("Lista nueva…"), "{}", ui.screen());
    ui.key(KeyCode::Esc);
    ui.keys("4D");
    let shown = dialog(&ui);
    assert!(
        shown.contains("Sí, borrarla") && shown.contains("No, conservarla"),
        "{shown}"
    );
}
