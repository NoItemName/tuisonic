use rusonic_cli_app::Section;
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

/// A click, late enough not to join the one before.
fn click(ui: &mut Ui, at: Position) {
    ui.ms(500);
    mouse(ui, MouseEventKind::Down(MouseButton::Left), at);
    mouse(ui, MouseEventKind::Up(MouseButton::Left), at);
    ui.settle();
}

fn double_click(ui: &mut Ui, at: Position) {
    ui.ms(500);
    for _ in 0..2 {
        mouse(ui, MouseEventKind::Down(MouseButton::Left), at);
        mouse(ui, MouseEventKind::Up(MouseButton::Left), at);
    }
    ui.settle();
}

fn wheel(ui: &mut Ui, up: bool, at: Position) {
    let kind = if up {
        MouseEventKind::ScrollUp
    } else {
        MouseEventKind::ScrollDown
    };
    mouse(ui, kind, at);
    ui.settle();
}

/// The n-th row of an area.
fn row(area: Rect, n: u16) -> Position {
    Position::new(area.x + 2, area.y + n)
}

fn cursor(ui: &Ui) -> usize {
    ui.shell.state.page().unwrap().cursor
}

#[test]
fn a_click_on_a_breadcrumb_goes_back_to_that_level() {
    let mut ui = Ui::new(160, 45);
    let list = ui.shell.hits.list;
    double_click(&mut ui, row(list, 1));
    assert!(ui.screen().contains("Artistas › Artista 0001"));
    // Each level is clickable on the top border of the list.
    let root = ui.shell.hits.crumbs[0].0;
    click(&mut ui, Position::new(root.x, root.y));
    assert!(!ui.screen().contains("Artistas › Artista 0001"));
    assert!(ui.screen().contains("Artistas"));
}

#[test]
fn a_click_selects_and_a_double_click_opens() {
    let mut ui = Ui::new(160, 45);
    let list = ui.shell.hits.list;
    click(&mut ui, row(list, 2));
    assert_eq!(cursor(&ui), 2);
    assert_eq!(ui.library.asked("artist ar"), 0);
    // Two slow clicks are not a double one.
    click(&mut ui, row(list, 2));
    assert_eq!(ui.library.asked("artist ar"), 0);
    double_click(&mut ui, row(list, 1));
    assert_eq!(ui.library.asked("artist ar1"), 1);
    assert!(ui.screen().contains("Artistas › Artista 0001"));
}

#[test]
fn the_gap_under_a_short_list_opens_nothing() {
    let mut ui = Ui::new(160, 45);
    let list = ui.shell.hits.list;
    double_click(&mut ui, row(list, 1));
    let depth = ui.shell.state.stacks[0].len();
    double_click(&mut ui, row(list, list.height - 1));
    assert_eq!(cursor(&ui), 0, "the last row is not selected either");
    assert_eq!(ui.shell.state.stacks[0].len(), depth);

    ui.keys("m");
    let list = ui.shell.hits.list;
    double_click(&mut ui, row(list, list.height - 1));
    assert!(ui.shell.state.gallery.is_some(), "nothing was chosen");
}

#[test]
fn two_quick_clicks_on_different_rows_only_select() {
    let mut ui = Ui::new(160, 45);
    let list = ui.shell.hits.list;
    click(&mut ui, row(list, 0));
    mouse(
        &mut ui,
        MouseEventKind::Down(MouseButton::Left),
        row(list, 1),
    );
    assert_eq!(cursor(&ui), 1);
    assert_eq!(ui.library.asked("artist ar"), 0);
}

#[test]
fn clicking_shuffle_and_repeat_toggles_them() {
    use rusonic_cli_app::Repeat;
    let mut ui = Ui::unstarted(160, 45);
    ui.library.set().artists = 3000;
    ui.start();
    let (shuffle, repeat) = (ui.shell.hits.shuffle, ui.shell.hits.repeat);
    assert!(shuffle.width > 0 && repeat.width > 0, "{}", ui.screen());
    assert!(repeat.x > shuffle.x, "repeat sits right of shuffle");

    click(&mut ui, Position::new(shuffle.x + 1, shuffle.y));
    assert!(ui.shell.state.queue.shuffle, "{}", ui.screen());
    click(&mut ui, Position::new(shuffle.x + 1, shuffle.y));
    assert!(!ui.shell.state.queue.shuffle);

    click(&mut ui, Position::new(repeat.x + 1, repeat.y));
    assert_eq!(ui.shell.state.queue.repeat, Repeat::All);
    click(&mut ui, Position::new(repeat.x + 1, repeat.y));
    assert_eq!(ui.shell.state.queue.repeat, Repeat::One);
    click(&mut ui, Position::new(repeat.x + 1, repeat.y));
    assert_eq!(ui.shell.state.queue.repeat, Repeat::Off);
}

#[test]
fn a_click_on_the_sidebar_changes_section() {
    let mut ui = Ui::new(160, 45);
    let sidebar = ui.shell.hits.sidebar;
    click(&mut ui, row(sidebar, 2));
    assert_eq!(ui.shell.state.section, Section::Random);
    assert_eq!(ui.shell.state.focus, Focus::Sidebar);
    // Below the last section nothing happens.
    click(&mut ui, row(sidebar, 8));
    assert_eq!(ui.shell.state.section, Section::Random);
}

#[test]
fn the_wheel_moves_what_is_under_the_pointer() {
    let mut ui = Ui::unstarted(160, 45);
    ui.library.set().artists = 3000;
    ui.start();
    let (list, sidebar, volume, now) = (
        ui.shell.hits.list,
        ui.shell.hits.sidebar,
        ui.shell.hits.volume,
        ui.shell.hits.now,
    );
    wheel(&mut ui, false, row(list, 0));
    wheel(&mut ui, false, row(list, 0));
    assert_eq!(cursor(&ui), 6);
    wheel(&mut ui, true, row(list, 0));
    assert_eq!(cursor(&ui), 3);
    for _ in 0..3 {
        wheel(&mut ui, true, row(list, 0));
    }
    assert_eq!(cursor(&ui), 0, "stops at the top");

    wheel(&mut ui, false, row(sidebar, 0));
    assert_eq!(ui.shell.state.section, Section::Albums);
    wheel(&mut ui, true, row(sidebar, 0));
    assert_eq!(ui.shell.state.section, Section::Artists);

    wheel(&mut ui, true, row(volume, 0));
    assert!(ui.line(volume.y).contains("vol  55 %"), "{}", ui.screen());
    for _ in 0..30 {
        wheel(&mut ui, false, row(volume, 0));
    }
    assert!(ui.line(volume.y).contains("vol   0 %"));
    assert_eq!(ui.player.deck().status.volume, 0.0);

    let before = (cursor(&ui), ui.shell.state.section);
    wheel(&mut ui, false, row(now, 0));
    wheel(&mut ui, false, Position::new(0, 0));
    assert_eq!((cursor(&ui), ui.shell.state.section), before);
}

#[test]
fn clicks_on_nothing_do_nothing() {
    let mut ui = Ui::new(160, 45);
    ui.play();
    let calls = ui.player.deck().log.len();
    let title = Position::new(1, ui.line_of(" ▶ Tema 01"));
    for at in [
        title,
        Position::new(159, 44),
        Position::new(0, 3),
        Position::new(500, 500),
    ] {
        click(&mut ui, at);
        mouse(&mut ui, MouseEventKind::Moved, at);
        mouse(&mut ui, MouseEventKind::Down(MouseButton::Right), at);
        mouse(&mut ui, MouseEventKind::Drag(MouseButton::Left), at);
    }
    assert_eq!(ui.player.deck().log.len(), calls);
    assert_eq!(ui.shell.state.focus, Focus::List);
}

#[test]
fn the_now_playing_panel_takes_focus_and_opens_full_screen() {
    let mut ui = Ui::new(160, 45);
    ui.play();
    let now = ui.shell.hits.now;
    click(&mut ui, row(now, 1));
    assert_eq!(ui.shell.state.focus, Focus::Now);
    assert!(!ui.shell.state.full);
    double_click(&mut ui, row(now, 1));
    assert!(ui.shell.state.full);
}

#[test]
fn clicking_the_bar_seeks_to_that_column_and_dragging_follows() {
    let mut ui = Ui::new(100, 30);
    ui.play();
    let bar = ui.shell.hits.progress;
    let at = |x: u16| Position::new(x, bar.bottom() - 1);
    let seeks = |ui: &Ui| ui.player.count("seek");
    let last = |ui: &Ui| {
        let deck = ui.player.deck();
        deck.log
            .iter()
            .rev()
            .find(|c| c.starts_with("seek"))
            .cloned()
            .unwrap()
    };
    click(&mut ui, at(bar.x));
    assert_eq!(last(&ui), "seek 0");
    click(&mut ui, at(bar.x + bar.width / 2));
    assert_eq!(last(&ui), "seek 100");
    click(&mut ui, at(bar.right() - 1));
    let near_end = 200 * u64::from(bar.width - 1) / u64::from(bar.width);
    assert_eq!(last(&ui), format!("seek {near_end}"));

    let count = seeks(&ui);
    mouse(
        &mut ui,
        MouseEventKind::Down(MouseButton::Left),
        at(bar.x + 1),
    );
    mouse(
        &mut ui,
        MouseEventKind::Drag(MouseButton::Left),
        at(bar.x + 1),
    );
    assert_eq!(seeks(&ui), count + 1, "same column, no new seek");
    // The pointer may leave the bar, to either side and vertically.
    mouse(
        &mut ui,
        MouseEventKind::Drag(MouseButton::Left),
        Position::new(99, 0),
    );
    // The end itself would start the next song.
    assert_eq!(last(&ui), "seek 199");
    mouse(
        &mut ui,
        MouseEventKind::Drag(MouseButton::Left),
        Position::new(0, 0),
    );
    assert_eq!(last(&ui), "seek 0");
    mouse(
        &mut ui,
        MouseEventKind::Up(MouseButton::Left),
        Position::new(0, 0),
    );
    let count = seeks(&ui);
    mouse(
        &mut ui,
        MouseEventKind::Drag(MouseButton::Left),
        at(bar.x + 9),
    );
    assert_eq!(seeks(&ui), count, "the drag ended");
}

#[test]
fn after_a_resize_the_new_places_count() {
    let mut ui = Ui::new(160, 45);
    let old = ui.shell.hits.progress;
    ui.play();
    ui.terminal.backend_mut().resize(80, 24);
    ui.send(Event::Resize(80, 24));
    let bar = ui.shell.hits.progress;
    assert_ne!(old, bar);
    click(&mut ui, Position::new(bar.x, bar.y));
    assert_eq!(ui.player.count("seek 0"), 1);
    let count = ui.player.count("seek");
    click(&mut ui, Position::new(old.x + 20, old.y));
    assert_eq!(ui.player.count("seek"), count, "outside the screen now");
    // Too small to show anything: nothing is clickable.
    ui.terminal.backend_mut().resize(50, 10);
    ui.send(Event::Resize(50, 10));
    let calls = ui.player.deck().log.len();
    click(&mut ui, Position::new(bar.x, bar.y.min(9)));
    assert_eq!(ui.player.deck().log.len(), calls);
}

#[test]
fn a_click_on_the_search_box_starts_typing_and_elsewhere_stops() {
    let mut ui = Ui::new(160, 45);
    let search = ui.shell.hits.search;
    click(&mut ui, row(search, 1));
    assert!(ui.shell.state.typing);
    ui.keys("ab");
    let list = ui.shell.hits.list;
    mouse(&mut ui, MouseEventKind::ScrollDown, row(list, 0));
    assert!(ui.shell.state.typing, "the wheel does not leave the box");
    click(&mut ui, row(list, 2));
    assert!(!ui.shell.state.typing);
    assert_eq!(ui.shell.state.query, "ab");
    assert_eq!(ui.library.asked("search ab"), 1);
}

#[test]
fn the_gallery_takes_the_mouse() {
    let mut ui = Ui::new(160, 45);
    ui.keys("m");
    let (list, tabs) = (ui.shell.hits.list, ui.shell.hits.tabs);
    let gallery = |ui: &Ui| ui.shell.state.gallery.as_ref().map(|g| (g.tab, g.cursor));
    wheel(&mut ui, false, row(list, 0));
    wheel(&mut ui, false, Position::new(0, 0));
    assert_eq!(gallery(&ui).unwrap().1[0], 2);
    wheel(&mut ui, true, row(list, 0));
    assert_eq!(gallery(&ui).unwrap().1[0], 1);
    click(&mut ui, row(list, 2));
    assert_eq!(gallery(&ui).unwrap().1[0], 2);
    click(&mut ui, row(tabs[1], 0));
    assert_eq!(gallery(&ui).unwrap().0, 1);
    click(&mut ui, Position::new(0, 0));
    mouse(&mut ui, MouseEventKind::Moved, Position::new(0, 0));
    assert_eq!(gallery(&ui).unwrap().0, 1);
    let list = ui.shell.hits.list;
    double_click(&mut ui, row(list, 1));
    assert_eq!(gallery(&ui), None);
    assert!(ui.shell.scenery.pinned()[1].is_some());
}

#[test]
fn the_mouse_is_ignored_under_the_help() {
    let mut ui = Ui::new(160, 45);
    let sidebar = ui.shell.hits.sidebar;
    ui.keys("?");
    click(&mut ui, row(sidebar, 2));
    wheel(&mut ui, false, row(sidebar, 0));
    assert_eq!(ui.shell.state.section, Section::Artists);
    assert!(ui.shell.state.help);
}

#[test]
fn the_settings_button_opens_a_panel_the_mouse_changes() {
    use rusonic_cli_app::Setting;
    let mut ui = Ui::new(160, 45);
    let button = ui.shell.hits.settings_button;
    assert_eq!(ui.find("⚙ ajustes").y, button.y);
    click(&mut ui, Position::new(button.x + 2, button.y));
    assert_eq!(ui.shell.state.settings_panel, Some(0), "{}", ui.screen());

    let rows = ui.shell.hits.settings_rows;
    click(&mut ui, row(rows, 0));
    assert_eq!(ui.shell.state.status.volume, 0.6);
    assert!(ui.text_in(rows).contains("60 %"), "{}", ui.screen());
    wheel(&mut ui, false, row(rows, 0));
    assert_eq!(ui.shell.state.settings_panel, Some(1));
    assert!(!ui.shell.state.queue.shuffle, "the wheel only moves");

    // Every row can be clicked, and the ones for art pin it.
    for (i, setting) in (0..).zip(Setting::ALL) {
        if matches!(setting, Setting::Character | Setting::Scene) {
            click(&mut ui, row(rows, i));
        }
    }
    let [character, scene] = ui.shell.scenery.pinned();
    assert!(character.is_some() && scene.is_some(), "{}", ui.screen());

    click(&mut ui, Position::new(0, 0));
    assert_eq!(ui.shell.state.settings_panel, None);
}

#[test]
fn a_short_terminal_scrolls_the_settings() {
    let mut ui = Ui::new(60, 15);
    ui.keys("o");
    for _ in 0..20 {
        ui.key(KeyCode::Down);
    }
    let rows = ui.shell.hits.settings_rows;
    assert!(ui.text_in(rows).contains("Navegación"), "{}", ui.screen());
    assert!(ui.text_in(rows).contains("Música"), "{}", ui.screen());
    // Above the only folder there is a header, which does nothing.
    click(&mut ui, row(rows, rows.height - 2));
    assert_eq!(ui.shell.state.browse, rusonic_cli_domain::Browse::Tags);
    click(&mut ui, row(rows, rows.height - 1));
    assert!(ui.shell.state.hidden_folders.contains("m0"));
    // The source hears of it before being asked for the artists again.
    assert!(ui.library.asked("hide m0") > 0);
    assert!(ui.text_in(rows).contains("no visible"), "{}", ui.screen());
    click(&mut ui, row(rows, rows.height - 3));
    assert_eq!(ui.shell.state.theme.as_deref(), Some("latte"));
    // Choosing a row higher up scrolls the list, so look for this one again.
    let browse = ui.find("Navegación");
    click(&mut ui, browse);
    assert_eq!(ui.shell.state.browse, rusonic_cli_domain::Browse::Folders);
}

#[test]
fn the_settings_say_when_there_are_no_folders() {
    let mut ui = Ui::unstarted(100, 30);
    ui.library.catalogue.lock().expect("catalogue").roots = 0;
    ui.start();
    ui.keys("o");
    ui.ms(500);
    assert!(ui.screen().contains("No hay carpetas"), "{}", ui.screen());
}

#[test]
fn the_transport_buttons_take_the_mouse() {
    let mut ui = Ui::new(100, 30);
    ui.play();
    let (previous, play, next) = (
        ui.shell.hits.previous,
        ui.shell.hits.play_pause,
        ui.shell.hits.next,
    );
    assert!(previous.width > 0 && play.width > 0 && next.width > 0);
    assert!(previous.x < play.x && play.x < next.x, "{}", ui.screen());
    assert!(ui.line(play.y).contains('⏸'), "{}", ui.screen());

    let starts = ui.player.count("play");
    click(&mut ui, Position::new(next.x + 1, next.y));
    assert!(ui.player.count("play") > starts, "{}", ui.screen());

    let starts = ui.player.count("play");
    click(&mut ui, Position::new(previous.x + 1, previous.y));
    assert!(ui.player.count("play") > starts, "{}", ui.screen());

    click(&mut ui, Position::new(play.x + 1, play.y));
    assert!(ui.line(play.y).contains('▶'), "{}", ui.screen());
    click(&mut ui, Position::new(play.x + 1, play.y));
    assert!(ui.line(play.y).contains('⏸'), "{}", ui.screen());
}
