//! Favorites, ratings and the context menu, in the running interface.

use rusonic_cli_app::Section;
use rusonic_cli_domain::{Mark, Starred};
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

fn right(ui: &mut Ui, at: Position) {
    ui.ms(500);
    mouse(ui, MouseEventKind::Down(MouseButton::Right), at);
    ui.settle();
}

fn left(ui: &mut Ui, at: Position) {
    ui.ms(500);
    mouse(ui, MouseEventKind::Down(MouseButton::Left), at);
    mouse(ui, MouseEventKind::Up(MouseButton::Left), at);
    ui.settle();
}

/// The n-th row of the list.
fn row(ui: &Ui, n: u16) -> Position {
    let list = ui.shell.hits.list;
    Position::new(list.x + 2, list.y + n)
}

fn menu(ui: &Ui) -> String {
    assert!(ui.shell.state.menu.is_some(), "{}", ui.screen());
    ui.text_in(ui.shell.hits.menu)
}

fn cursor(ui: &Ui) -> usize {
    ui.shell.state.page().unwrap().cursor
}

/// The random songs listed.
fn songs_listed(width: u16, height: u16) -> Ui {
    let mut ui = Ui::new(width, height);
    ui.keys("3");
    ui
}

#[test]
fn the_keys_star_and_rate_and_the_rows_show_it() {
    let mut ui = songs_listed(120, 40);
    ui.keys("s");
    assert_eq!(ui.library.asked("mark Song(SongId(\"s1\")) Star(true)"), 1);
    assert!(
        ui.line(ui.line_of("Tema 01")).contains('♥'),
        "{}",
        ui.screen()
    );
    ui.keys("R");
    let shown = menu(&ui);
    assert!(
        shown.contains("★★★★★") && shown.contains("● Sin puntaje"),
        "{shown}"
    );
    for _ in 0..3 {
        ui.key(KeyCode::Up);
    }
    ui.enter();
    assert_eq!(ui.library.asked("mark Song(SongId(\"s1\")) Rate(3)"), 1);
    assert!(
        ui.line(ui.line_of("Tema 01")).contains("♥ ★3"),
        "{}",
        ui.screen()
    );
    // What is playing shows it too, and `*` marks it from anywhere.
    ui.enter();
    ui.keys("1*");
    assert_eq!(ui.library.asked("mark Song(SongId(\"s1\")) Star(false)"), 1);
    assert!(ui.screen().contains("★3") && !ui.screen().contains('♥'));
}

#[test]
fn a_refused_star_is_taken_back_with_a_notice() {
    let mut ui = songs_listed(120, 40);
    ui.library.set().error = Some(SourceError::Forbidden);
    ui.keys("s");
    assert!(!ui.screen().contains('♥'), "{}", ui.screen());
    assert!(ui.screen().contains("permiso"), "{}", ui.screen());
}

#[test]
fn the_palette_offers_the_same() {
    let mut ui = songs_listed(120, 40);
    ui.send(Event::Key(KeyEvent::new(
        KeyCode::Char('p'),
        KeyModifiers::CONTROL,
    )));
    ui.keys("puntuar: 4");
    ui.enter();
    assert_eq!(ui.library.asked("mark Song(SongId(\"s1\")) Rate(4)"), 1);
    ui.send(Event::Key(KeyEvent::new(
        KeyCode::Char('p'),
        KeyModifiers::CONTROL,
    )));
    ui.keys("favorito");
    let names: Vec<_> = ui.shell.commands().into_iter().map(|e| e.name).collect();
    assert!(names.len() >= 2, "{names:?}");
}

#[test]
fn the_favorites_have_a_section_on_key_six() {
    let mut ui = Ui::new(120, 40);
    ui.keys("6");
    assert!(
        ui.screen().contains("Todavía no hay favoritos"),
        "{}",
        ui.screen()
    );
    let mut starred = Starred::default();
    let mut liked = album(4);
    liked.mark = Mark {
        starred: true,
        rating: Some(2),
    };
    starred.found.albums.push(liked);
    starred.found.songs.push(song(2));
    ui.library.set().starred = starred;
    ui.keys("16");
    assert_eq!(ui.shell.state.section, Section::Favorites);
    assert!(ui.line(ui.line_of("Disco 0004")).contains("♥ ★2"));
    assert!(ui.screen().contains("Álbumes") && ui.screen().contains("Tema 02"));
}

#[test]
fn a_server_without_favorites_says_so() {
    let mut ui = Ui::unstarted(120, 40);
    // What the shell reads from the profile of an old server.
    ui.shell.state.no_favorites = true;
    ui.start();
    ui.keys("6");
    assert!(
        ui.screen().contains("no admite favoritos"),
        "{}",
        ui.screen()
    );
    ui.keys("3s");
    assert_eq!(ui.library.asked("mark"), 0);
}

#[test]
fn a_right_click_moves_to_the_row_and_opens_its_menu() {
    let mut ui = songs_listed(120, 40);
    let at = row(&ui, 2);
    right(&mut ui, at);
    assert_eq!(cursor(&ui), 2);
    let shown = menu(&ui);
    assert!(
        shown.contains("Tema 03") && shown.contains("Reproducir"),
        "{shown}"
    );
    assert!(shown.contains(" a │") && shown.contains(" s │"), "{shown}");
    // The wheel moves inside it, a right click inside does nothing.
    let popup = ui.shell.hits.menu;
    mouse(&mut ui, MouseEventKind::ScrollDown, at);
    mouse(&mut ui, MouseEventKind::ScrollUp, at);
    mouse(&mut ui, MouseEventKind::ScrollDown, at);
    assert_eq!(ui.shell.state.menu.as_ref().unwrap().cursor, 1);
    let inside = Position::new(popup.x + 2, popup.y + 2);
    right(&mut ui, inside);
    mouse(&mut ui, MouseEventKind::Moved, inside);
    assert_eq!(cursor(&ui), 2);
    // A click on an entry runs it.
    left(&mut ui, inside);
    assert!(ui.shell.state.menu.is_none());
    assert_eq!(ui.shell.state.queue.entries.len(), 1);
    assert_eq!(ui.shell.state.queue.entries[0].song.title, "Tema 03");
}

#[test]
fn a_click_outside_or_escape_closes_it() {
    let mut ui = songs_listed(120, 40);
    let first = row(&ui, 0);
    right(&mut ui, first);
    ui.key(KeyCode::Esc);
    ui.settle();
    assert!(ui.shell.state.menu.is_none() && !ui.shell.state.quit);
    right(&mut ui, first);
    left(&mut ui, Position::new(110, 2));
    assert!(ui.shell.state.menu.is_none());
    assert!(ui.shell.state.queue.entries.is_empty(), "nothing ran");
    // A right click outside opens the menu of what it is on.
    right(&mut ui, first);
    let popup = ui.shell.hits.menu;
    let other = Position::new(popup.right() + 1, first.y + 2);
    right(&mut ui, other);
    assert_eq!(cursor(&ui), 2);
    assert!(menu(&ui).contains("Tema 03"));
    // Below the rows there is nothing to open.
    ui.key(KeyCode::Esc);
    let empty = row(&ui, 9);
    right(&mut ui, empty);
    assert!(ui.shell.state.menu.is_none());
}

#[test]
fn headers_and_the_sidebar_open_nothing() {
    let mut ui = Ui::new(120, 40);
    let mut starred = Starred::default();
    starred.found.songs.push(song(2));
    ui.library.set().starred = starred;
    ui.keys("6");
    let header = row(&ui, 0);
    right(&mut ui, header);
    assert!(ui.shell.state.menu.is_none(), "{}", ui.screen());
    let sidebar = ui.find("Playlists");
    right(&mut ui, sidebar);
    assert!(ui.shell.state.menu.is_none());
    ui.keys("o");
    assert!(ui.shell.state.settings_panel.is_some());
    let under = row(&ui, 1);
    right(&mut ui, under);
    assert!(ui.shell.state.menu.is_none(), "settings cover the list");
}

#[test]
fn it_fits_on_a_small_terminal_wherever_it_is_opened() {
    let mut ui = Ui::new(60, 15);
    ui.library.set().songs = (1..=30).map(song).collect();
    ui.keys("3");
    let list = ui.shell.hits.list;
    for at in [
        Position::new(list.right() - 1, list.bottom() - 1),
        Position::new(list.x, list.y),
    ] {
        right(&mut ui, at);
        let popup = ui.shell.hits.menu;
        assert!(popup.right() <= 60 && popup.bottom() <= 15, "{popup:?}");
        let shown = menu(&ui);
        assert_eq!(shown.matches(['╭', '╮', '╰', '╯']).count(), 4, "{shown}");
        ui.key(KeyCode::Esc);
    }
}

#[test]
fn the_key_opens_it_next_to_the_cursor() {
    let mut ui = songs_listed(120, 40);
    ui.key(KeyCode::Down);
    ui.keys("i");
    let popup = ui.shell.hits.menu;
    assert_eq!(popup.y, row(&ui, 1).y + 1);
    assert!(menu(&ui).contains("Tema 02"));
    ui.keys("i");
    assert!(ui.shell.state.menu.is_none());
    ui.keys("a");
}

#[test]
fn what_plays_full_screen_has_its_menu_with_or_without_the_words() {
    for keys in ["f", "fy"] {
        let mut ui = Ui::new(120, 40);
        ui.play();
        ui.keys(keys);
        assert!(ui.shell.state.full);
        right(&mut ui, Position::new(60, 10));
        assert!(menu(&ui).contains("Tema 01"));
        ui.key(KeyCode::Esc);
        assert!(ui.shell.state.menu.is_none() && ui.shell.state.full);
        ui.keys("i");
        assert!(menu(&ui).contains("Tema 01"));
    }
    // The key of the words closes the menu.
    let mut ui = Ui::new(120, 40);
    ui.play();
    ui.keys("fiy");
    assert!(ui.shell.state.menu.is_none());
}

#[test]
fn the_panel_of_what_plays_has_a_menu_too() {
    let mut ui = Ui::new(160, 45);
    ui.play();
    let now = ui.shell.hits.now;
    assert!(now.width > 0, "{}", ui.screen());
    right(&mut ui, Position::new(now.x + 1, now.y + 1));
    assert!(menu(&ui).contains("Tema 01"));
    // Elsewhere there is nothing to act on.
    ui.key(KeyCode::Esc);
    right(&mut ui, Position::new(0, 0));
    assert!(ui.shell.state.menu.is_none());
}
