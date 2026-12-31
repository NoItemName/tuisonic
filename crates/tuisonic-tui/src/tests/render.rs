use tuisonic_domain::Lang;

use super::*;

const SIZES: [(u16, u16); 9] = [
    (160, 45),
    (140, 40),
    (100, 30),
    (96, 32),
    (80, 24),
    (80, 15),
    (70, 20),
    (60, 15),
    (60, 40),
];

const LONG: &str = "Canción larguísima con acentos y 日本語のとても長いタイトル que nunca termina de \
                    decir lo que quiere decir en tan poco sitio como el que hay en cualquier \
                    terminal razonable del mundo entero y parte del extranjero también";

/// A queue of one song whose texts fit nowhere.
fn playing_long(width: u16, height: u16) -> Ui {
    let mut ui = Ui::new(width, height);
    ui.library.set().songs = vec![Song {
        title: LONG.into(),
        artist: Some(LONG.into()),
        album: Some(LONG.into()),
        ..song(1)
    }];
    ui.play();
    ui.ms(5000);
    ui
}

/// Borders are unbroken: every corner column of a panel has only border glyphs.
fn assert_boxes_closed(ui: &Ui) {
    let buffer = ui.buffer();
    let area = buffer.area;
    for y in 0..area.height {
        for x in 0..area.width {
            if buffer[(x, y)].symbol() != "╭" {
                continue;
            }
            let right = (x + 1..area.width).find(|&r| buffer[(r, y)].symbol() == "╮");
            let right = right.unwrap_or_else(|| panic!("open box at {x},{y}:\n{}", ui.screen()));
            let bottom = (y + 1..area.height).find(|&b| buffer[(x, b)].symbol() == "╰");
            let bottom = bottom.unwrap_or_else(|| panic!("open box at {x},{y}:\n{}", ui.screen()));
            for side in y + 1..bottom {
                assert_eq!(buffer[(right, side)].symbol(), "│", "\n{}", ui.screen());
                assert_eq!(buffer[(x, side)].symbol(), "│", "\n{}", ui.screen());
            }
            assert_eq!(buffer[(right, bottom)].symbol(), "╯", "\n{}", ui.screen());
        }
    }
}

#[test]
fn every_size_keeps_search_focus_and_borders() {
    for (w, h) in SIZES {
        let ui = playing_long(w, h);
        let screen = ui.screen();
        assert!(
            screen.contains("Buscar en la biblioteca"),
            "{w}x{h}\n{screen}"
        );
        assert!(screen.contains('●'), "no focus at {w}x{h}\n{screen}");
        assert!(screen.contains("? ayuda"), "{w}x{h}\n{screen}");
        assert_boxes_closed(&ui);
    }
}

#[test]
fn long_texts_end_with_an_ellipsis() {
    for (w, h) in SIZES {
        let mut ui = playing_long(w, h);
        // The bar under the panels.
        let title = ui.find(" ▶ Canción").y;
        // The transport buttons stay at its end, after the cut.
        let line = ui.line(title);
        assert!(line.contains('…') && line.contains('⏭'), "{}", ui.screen());
        // The list row, up to its duration.
        let row = ui.text_in(ui.shell.hits.list);
        let row = row.lines().next().unwrap();
        assert!(row.contains('…') && row.contains("3:20"), "{w}x{h}: {row}");
        // The queue and the search title of a panel.
        ui.keys("5/");
        ui.paste(LONG);
        ui.ms(500);
        ui.settle();
        let top = ui.shell.hits.list.y - 1;
        assert!(ui.line(top).contains('…'), "{w}x{h}\n{}", ui.screen());
        assert_boxes_closed(&ui);
    }
}

#[test]
fn a_long_search_shows_its_end() {
    for (w, h) in SIZES {
        let mut ui = Ui::new(w, h);
        ui.keys("/");
        ui.paste(&"日本".repeat(90));
        ui.keys("fin");
        let row = ui.shell.hits.search;
        assert!(ui.text_in(row).contains("fin█"), "{w}x{h}\n{}", ui.screen());
    }
}

#[test]
fn long_messages_end_with_an_ellipsis() {
    let mut ui = Ui::new(80, 24);
    ui.shell.dispatch(Msg::Notice("ñandú ".repeat(40)));
    ui.shell.dispatch(Msg::Notice("日本語".repeat(40)));
    ui.shell.dispatch(Msg::Notice("corto".into()));
    ui.ms(100);
    // Resizing forces the frame: a notice from outside is no event.
    ui.send(Event::Resize(80, 24));
    let screen = ui.screen();
    assert!(screen.contains("  corto  "), "{screen}");
    for start in ["ñandú", "日本語"] {
        let at = ui.find(start);
        assert!(ui.line(at.y).contains('…'), "{screen}");
    }
}

#[test]
fn a_small_terminal_only_says_so() {
    for (w, h) in [(59, 40), (100, 14), (20, 5), (10, 1)] {
        let ui = Ui::new(w, h);
        let screen = ui.screen();
        if w >= 33 {
            assert!(screen.contains("Terminal muy chica"), "{screen}");
        }
        assert!(!screen.contains("Buscar"), "{screen}");
        assert!(ui.shell.hits.list.is_empty() && ui.shell.hits.search.is_empty());
    }
}

#[test]
fn panels_depend_on_the_width() {
    let has = |ui: &Ui, text: &str| ui.screen().contains(text);
    let wide = Ui::new(160, 45);
    for panel in ["Biblioteca", "Reproduciendo", "Escenario", "Artista 0000"] {
        assert!(has(&wide, panel), "{}", wide.screen());
    }
    let mut middle = Ui::new(80, 24);
    assert!(has(&middle, "Biblioteca") && !has(&middle, "Reproduciendo"));
    assert!(!has(&middle, "Escenario"));
    let mut narrow = Ui::new(70, 20);
    assert!(!has(&narrow, "● Biblioteca"));
    // The library takes the whole body while it has the focus.
    narrow.key(KeyCode::Tab);
    assert_eq!(narrow.shell.state.focus, Focus::Sidebar, "no hidden panel");
    assert!(has(&narrow, "● Biblioteca") && !has(&narrow, "Artista 0000"));
    narrow.key(KeyCode::Tab);
    assert_eq!(narrow.shell.state.focus, Focus::List);
    narrow.key(KeyCode::BackTab);
    assert_eq!(narrow.shell.state.focus, Focus::Sidebar);
    middle.keys("t");
    assert!(!has(&middle, "Biblioteca"));
    assert_eq!(middle.shell.hits.list.x, 1);
}

#[test]
fn a_wide_centre_puts_the_stage_in_a_column_beside_the_list() {
    // 160 columns leave 104 for the centre; a short screen does not matter.
    for (w, h) in [(160, 45), (160, 24)] {
        let mut ui = Ui::new(w, h);
        let stage = ui.find("Escenario");
        let list = ui.shell.hits.list;
        assert!(stage.x > list.right(), "{}", ui.screen());
        assert!(stage.y < list.y, "{}", ui.screen());
        assert!(ui.shell.hits.stage);
        ui.keys("e");
        assert!(!ui.screen().contains("Escenario"));
        assert!(!ui.shell.hits.stage);
        assert!(ui.shell.hits.list.width > list.width);
    }
}

#[test]
fn a_narrow_centre_keeps_the_stage_under_the_list() {
    // 140 columns leave 84 for the centre.
    let ui = Ui::new(140, 40);
    let stage = ui.find("Escenario");
    let list = ui.shell.hits.list;
    assert!(stage.y >= list.bottom(), "{}", ui.screen());
    assert!(stage.x <= list.x + 2, "{}", ui.screen());
}

#[test]
fn the_focus_moves_off_a_panel_that_disappears() {
    let mut ui = Ui::new(100, 30);
    ui.key(KeyCode::Tab);
    assert_eq!(ui.shell.state.focus, Focus::Now);
    assert!(ui.screen().contains("● Reproduciendo"));
    ui.terminal.backend_mut().resize(80, 24);
    ui.send(Event::Resize(80, 24));
    assert_eq!(ui.shell.state.focus, Focus::List);
    assert!(ui.screen().contains("● Artistas"), "{}", ui.screen());
}

#[test]
fn the_full_screen_keeps_the_character_beside_the_cover() {
    for (w, h) in SIZES {
        let mut ui = playing_long(w, h);
        ui.keys("V");
        let at = ui.find("● Reproduciendo — Esc cierra");
        let top = at.y;
        let buffer = ui.buffer();
        let left = (0..at.x)
            .rev()
            .find(|&x| buffer[(x, top)].symbol() == "╭")
            .unwrap();
        let right = (at.x..w)
            .find(|&x| buffer[(x, top)].symbol() == "╮")
            .unwrap();
        let bottom = (top..h)
            .find(|&y| buffer[(left, y)].symbol() == "╰")
            .unwrap();
        assert!(left <= 1 && right < w && bottom < h);
        // Nothing of the scene shows through the frame.
        for y in top + 1..bottom {
            for x in left + 1..right {
                let bg = buffer[(x, y)].bg;
                let symbol = buffer[(x, y)].symbol();
                assert!(
                    symbol == "▀" || bg == ratatui::style::Color::Rgb(17, 17, 27),
                    "{w}x{h} {x},{y}"
                );
            }
        }
        assert!(ui.screen().contains("Canción"));
        assert!(!ui.screen().contains("Buscar"), "full screen has no search");
        ui.key(KeyCode::Esc);
        assert!(ui.screen().contains("Buscar"));
    }
}

#[test]
fn ambient_shows_only_the_stage_the_title_and_the_bar() {
    let mut ui = Ui::new(100, 32);
    ui.keys("b");
    assert!(ui.screen().contains("Nada en reproducción"));
    ui.keys("b");
    ui.play();
    ui.keys("b");
    assert!(ui.line(0).contains("Tema 01 — Banda"), "{}", ui.screen());
    assert!(!ui.screen().contains("Biblioteca") && !ui.screen().contains("Buscar"));
    assert!(ui.line(31).contains("3:20"), "{}", ui.screen());
    assert_eq!(ui.shell.hits.progress.height, 2);
    // A song without artist shows only its name.
    ui.library.set().songs = vec![Song {
        artist: None,
        ..song(9)
    }];
    ui.keys("b33");
    ui.enter();
    ui.keys("b");
    assert_eq!(ui.line(0).trim(), "Tema 09");
}

#[test]
fn the_help_lists_every_key_at_every_size() {
    for (w, h) in SIZES {
        let mut ui = Ui::new(w, h);
        ui.keys("?");
        let screen = ui.screen();
        for (label, text, _) in Keymap::default().help_lines(Lang::Es) {
            let help = Keymap::default().fill(text, Lang::Es);
            let entry = screen.lines().any(|line| {
                line.split('│')
                    .any(|_| line.contains(&format!(" {label:<10}")))
            });
            assert!(entry, "{w}x{h}: {label} missing\n{screen}");
            if w >= 100 && h >= 24 {
                assert!(screen.contains(&help), "{help}\n{screen}");
            }
        }
        assert!(screen.contains("Ayuda — Esc cierra"));
        ui.key(KeyCode::Esc);
        assert!(!ui.screen().contains("Ayuda — Esc cierra"));
    }
}

#[test]
fn the_help_says_whether_the_library_is_shown() {
    let mut ui = Ui::new(160, 45);
    ui.keys("?");
    assert!(ui.screen().contains("Biblioteca (visible)"));
    ui.keys("?t?");
    assert!(ui.screen().contains("Biblioteca (oculta)"));
}

#[test]
fn the_interface_speaks_english_when_asked_to() {
    let mut ui = Ui::unstarted(160, 45);
    ui.shell.state.lang = Lang::En;
    ui.start();
    let screen = ui.screen();
    for text in ["Library", "Artists", "Stage", "Stopped", "vol", "⇄ off"] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    assert!(screen.contains("Search the library…") && screen.contains("? help"));
    ui.keys("zr");
    assert!(ui.screen().contains("⇄ shuffle") && ui.screen().contains("↻ all"));
    ui.keys("?");
    let help = ui.screen();
    for (_, text, _) in Keymap::default().help_lines(Lang::En) {
        let text = Keymap::default().fill(text, Lang::En);
        assert!(help.contains(&text), "{text}\n{help}");
    }
    assert!(help.contains("Help — Esc closes"));
    ui.keys("?m");
    let gallery = ui.screen();
    assert!(gallery.contains(" Characters  "), "{gallery}");
    assert!(gallery.contains(" Scenes "), "{gallery}");
}

#[test]
fn lists_say_when_they_load_fail_or_are_empty() {
    let mut ui = Ui::unstarted(100, 30);
    ui.library.set().error = Some(SourceError::Network("sin ruta".into()));
    ui.start();
    assert!(ui.screen().contains("✖ error de red: sin ruta"));
    assert!(ui.screen().contains("Enter para reintentar"));
    ui.library.set().error = None;
    ui.library.set().artists = 0;
    ui.enter();
    assert!(
        ui.screen().contains("La biblioteca está vacía"),
        "{}",
        ui.screen()
    );
    ui.keys("5");
    assert!(ui.screen().contains("La cola está vacía"));
    ui.library.set().artists = 3;
    // Before the answer arrives.
    ui.shell
        .dispatch(Msg::Action(Action::Go(tuisonic_app::Section::Albums)));
    ui.shell.draw(&mut ui.terminal).unwrap();
    assert!(ui.screen().contains("Cargando…"));
}

#[test]
fn every_kind_of_row_shows_its_detail() {
    let mut ui = Ui::new(160, 45);
    assert!(ui.text_in(ui.shell.hits.list).contains("2 álb."));
    ui.keys("2");
    let albums = ui.text_in(ui.shell.hits.list);
    assert!(albums.contains("Disco 0000  Banda") && albums.contains("2000"));
    ui.keys("4");
    assert!(ui.text_in(ui.shell.hits.list).contains("3 temas"));
    ui.keys("/abc");
    ui.ms(400);
    ui.settle();
    let found = ui.text_in(ui.shell.hits.list);
    assert!(
        found.contains("── Álbumes") && found.contains("── Canciones"),
        "{found}"
    );
    assert!(found.contains("Tema 01 de abc  Banda") && found.contains("3:20"));
}

#[test]
fn a_song_without_details_still_has_a_row() {
    let mut ui = Ui::new(100, 30);
    ui.library.set().songs = vec![Song {
        artist: None,
        album: None,
        year: None,
        track: None,
        duration: None,
        suffix: None,
        bit_rate: None,
        ..song(1)
    }];
    ui.play();
    let row = ui.text_in(ui.shell.hits.list);
    assert!(row.contains("▶    Tema 01"), "{row}");
    assert!(!row.contains(':'), "no duration to show: {row}");
    let options = ui.line(29);
    assert!(
        !options.contains("kbps") && options.contains("vol  50 %"),
        "{options}"
    );
    ui.keys("zr");
    let options = ui.line(29);
    assert!(
        options.contains("⇄ mezcla") && options.contains("↻ todo"),
        "{options}"
    );
    ui.keys("r");
    assert!(ui.line(29).contains("↻ uno"));
}

#[test]
fn a_queue_of_thousands_stays_around_the_cursor() {
    let mut ui = Ui::new(100, 30);
    ui.library.set().songs = (1..=5000).map(song).collect();
    ui.play();
    ui.keys("5G");
    let list = ui.shell.hits.list;
    let last = ui.text_in(list);
    assert!(
        last.lines().last().unwrap().contains("5000 Tema 5000"),
        "{last}"
    );
    assert_eq!(ui.shell.hits.scroll, 5000 - usize::from(list.height));
    // Past the end nothing moves.
    ui.keys("j");
    ui.key(KeyCode::PageDown);
    assert_eq!(ui.shell.state.queue_cursor, 4999);
    ui.keys("g");
    ui.keys("k");
    assert_eq!((ui.shell.state.queue_cursor, ui.shell.hits.scroll), (0, 0));
    ui.key(KeyCode::PageDown);
    assert_eq!(ui.shell.state.queue_cursor, usize::from(list.height));
    assert_eq!(ui.shell.hits.scroll, 1);
}

#[test]
fn thousands_of_albums_load_a_page_at_a_time() {
    let mut ui = Ui::new(100, 30);
    ui.library.set().albums = 250;
    // `keys` waits for the answers only after its last key, and G on a list
    // still loading has no end to jump to.
    ui.keys("2");
    ui.keys("G");
    ui.keys("G");
    ui.keys("G");
    assert_eq!(ui.library.asked("albums"), 3);
    assert!(ui.text_in(ui.shell.hits.list).contains("Disco 0249"));
}

/// The queue, or a list of songs, with a title of `columns` in the middle.
fn titled(width: u16, height: u16, count: u32, title: &str) -> Ui {
    let mut ui = Ui::new(width, height);
    let mut songs: Vec<Song> = (1..=count).map(song).collect();
    songs[count as usize / 2].title = title.into();
    ui.library.set().songs = songs;
    ui.keys("3");
    ui
}

/// Columns of the stage, without borders.
fn stage_columns(ui: &Ui) -> u16 {
    let at = ui.find("╭ Escenario");
    let area = ui.buffer().area;
    let right = (at.x..area.width)
        .find(|&x| ui.buffer()[(x, at.y)].symbol() == "╮")
        .unwrap();
    right - at.x - 1
}

#[test]
fn the_stage_takes_what_the_names_leave() {
    // 200 columns leave 144 for the centre.
    let short = titled(200, 50, 3, "Corto");
    assert_eq!(stage_columns(&short), 144 - 36 - 2);
    let title = "Un nombre de canción bastante más largo que los demás";
    let long = titled(200, 50, 3, title);
    assert!(long.screen().contains(title), "{}", long.screen());
    assert!(!long.text_in(long.shell.hits.list).contains('…'));
    assert!(stage_columns(&long) < stage_columns(&short));
    // Not a column more than needed.
    let list = long.shell.hits.list;
    let row = long.line(long.line_of(title));
    let row: String = row.chars().skip(usize::from(list.x)).collect();
    assert!(row.contains("Banda 3:20 │"), "{row}");
    // A name that fits nowhere leaves the stage its minimum.
    let endless = titled(200, 50, 3, LONG);
    assert_eq!(stage_columns(&endless), 44 - 2);
    assert!(endless.text_in(endless.shell.hits.list).contains('…'));
}

#[test]
fn wide_characters_count_for_what_they_take() {
    let title = "日本語のとても長いタイトルがここにあります";
    let ui = titled(200, 50, 3, title);
    let list = ui.shell.hits.list;
    assert!(ui.text_in(list).contains(title), "{}", ui.screen());
    assert!(list.width > 42 + 4, "two columns per character");
}

#[test]
fn scrolling_does_not_move_the_stage() {
    let title = "Un nombre de canción bastante más largo que los demás";
    let mut ui = titled(200, 30, 200, title);
    let (columns, list) = (stage_columns(&ui), ui.shell.hits.list);
    assert!(!ui.screen().contains(title), "far from the first rows");
    for keys in ["jjjjjjjjjjjjjjj", "G", "k"] {
        ui.keys(keys);
        assert_eq!(stage_columns(&ui), columns, "{keys}");
        assert_eq!(ui.shell.hits.list, list);
    }
}

#[test]
fn a_list_that_loads_keeps_the_stage_in_place() {
    let title = "Un nombre de canción bastante más largo que los demás";
    let mut ui = titled(200, 50, 3, title);
    let columns = stage_columns(&ui);
    let page = ui.shell.state.stacks[ui.shell.state.section.index()].last_mut();
    page.unwrap().content = tuisonic_app::Load::Loading;
    ui.send(Event::Resize(200, 50));
    assert!(ui.screen().contains("Cargando"), "{}", ui.screen());
    assert_eq!(stage_columns(&ui), columns);
}

#[test]
fn under_the_list_the_stage_takes_the_rows_left() {
    let few = titled(120, 50, 3, "Corto");
    let many = titled(120, 50, 100, "Corto");
    let stage = |ui: &Ui| 50 - ui.find("╭ Escenario").y;
    assert!(few.shell.hits.list.height >= 6, "{}", few.screen());
    assert!(stage(&few) > stage(&many), "{}", few.screen());
    // The body is 43 rows; the list takes 60 % at most.
    assert_eq!(many.shell.hits.list.height + 2, 43 * 60 / 100);
    assert_eq!(few.shell.hits.list.height + 2, 8);
}

#[test]
fn the_measure_of_a_row_is_what_it_takes() {
    use tuisonic_domain::Mark;
    let mark = Mark {
        starred: true,
        rating: Some(4),
    };
    for (n, title) in ["Tema", "日本語", "Año — ñandú"].into_iter().enumerate() {
        let ui = {
            let mut ui = Ui::new(200, 50);
            ui.library.set().songs = vec![Song {
                title: title.repeat(6),
                duration: Some(Duration::from_secs(if n == 0 { 59 } else { 6000 })),
                mark,
                ..song(1)
            }];
            ui.play();
            ui
        };
        let list = ui.shell.hits.list;
        assert!(list.width > 34, "wider than the minimum");
        let text = ui.text_in(Rect { height: 1, ..list });
        assert!(!text.contains('…'), "{text}");
        let time = if n == 0 { "0:59" } else { "100:00" };
        // The marks come right after the gap.
        assert!(text.contains(&format!("Banda  ♥ ★4  {time}")), "{text}");
    }
}
