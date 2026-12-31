use rusonic_cli_domain::Lang;

use super::*;

fn named(names: &[&str]) -> Vec<Entry> {
    names
        .iter()
        .map(|name| Entry {
            name: (*name).into(),
            keys: String::new(),
            action: Action::Help,
        })
        .collect()
}

fn found(names: &[&str], query: &str) -> Vec<String> {
    matches(named(names), query)
        .into_iter()
        .map(|e| e.name)
        .collect()
}

#[test]
fn case_and_accents_do_not_matter() {
    let names = ["Canción", "Álbumes", "Año"];
    assert_eq!(found(&names, "cancion"), ["Canción"]);
    assert_eq!(found(&names, "CANCIÓN"), ["Canción"]);
    assert_eq!(found(&names, "albu"), ["Álbumes"]);
    // "Canción" has the letters too, but not together.
    assert_eq!(found(&names, "ano"), ["Año", "Canción"]);
    // Accents typed as a separate mark.
    assert_eq!(found(&names, "a\u{301}lbu"), ["Álbumes"]);
}

#[test]
fn an_empty_query_keeps_everything_in_order() {
    assert_eq!(found(&["b", "a"], "  "), ["b", "a"]);
}

#[test]
fn starts_come_before_the_rest() {
    let names = [
        "Arrastre suave", // scattered: s..a
        "Posar",          // inside a word
        "Ir a salir",     // start of a word
        "Salir",          // start of the name
    ];
    assert_eq!(
        found(&names, "sa"),
        ["Salir", "Ir a salir", "Posar", "Arrastre suave"]
    );
}

#[test]
fn initials_and_scattered_letters_match() {
    let names = ["Mostrar / ocultar escenario", "Modo ambiente", "Mezcla"];
    // Initials beat letters scattered in one word.
    assert_eq!(found(&names, "moe")[0], "Mostrar / ocultar escenario");
    assert_eq!(found(&names, "mzl"), ["Mezcla"]);
    assert!(found(&names, "zzz").is_empty());
}

#[test]
fn every_word_has_to_match_in_any_order() {
    let names = ["Tema: latte", "Tema: mocha", "Escena: Gato"];
    assert_eq!(found(&names, "tema la"), ["Tema: latte"]);
    assert_eq!(found(&names, "latte tema"), ["Tema: latte"]);
    assert!(found(&names, "tema gato").is_empty());
}

#[test]
fn tighter_matches_come_first() {
    let names = ["a xxxx b", "a x b"];
    assert_eq!(found(&names, "ax b")[0], "a x b");
}

#[test]
fn the_keys_move_type_run_and_close() {
    let found = named(&["a", "b", "c"]);
    let mut palette = Palette::default();
    let press =
        |palette: &mut Palette, code| palette.key(KeyEvent::new(code, KeyModifiers::NONE), &found);
    for (code, cursor) in [
        (KeyCode::Down, 1),
        (KeyCode::Tab, 2),
        (KeyCode::Down, 2),
        (KeyCode::Up, 1),
        (KeyCode::BackTab, 0),
        (KeyCode::End, 2),
        (KeyCode::Home, 0),
        (KeyCode::PageDown, 2),
        (KeyCode::PageUp, 0),
        (KeyCode::F(5), 0),
    ] {
        assert_eq!(press(&mut palette, code), Outcome::Stay);
        assert_eq!(palette.cursor, cursor, "{code:?}");
    }
    press(&mut palette, KeyCode::Down);
    press(&mut palette, KeyCode::Char('x'));
    assert_eq!((palette.query.as_str(), palette.cursor), ("x", 0));
    press(&mut palette, KeyCode::Backspace);
    assert_eq!(palette.query, "");
    // AltGr types; Ctrl alone does not.
    let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    palette.key(KeyEvent::new(KeyCode::Char('@'), altgr), &found);
    let ctrl = KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL);
    palette.key(ctrl, &found);
    assert_eq!(palette.query, "@");
    assert_eq!(
        press(&mut palette, KeyCode::Enter),
        Outcome::Run(Action::Help)
    );
    assert_eq!(press(&mut palette, KeyCode::Esc), Outcome::Close);
    let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(palette.key(enter, &[]), Outcome::Stay);
}

#[test]
fn the_names_follow_the_language() {
    for (lang, section, theme) in [
        (Lang::Es, "Sección: Artistas", "Tema: mocha"),
        (Lang::En, "Section: Artists", "Theme: mocha"),
    ] {
        let mut state = State::default();
        state.lang = lang;
        state.themes = vec!["mocha".into()];
        let (scenery, _) = Scenery::load(None, lang);
        let entries = entries(&state, &Keymap::default(), &scenery, true);
        for name in [section, theme] {
            assert!(entries.iter().any(|e| e.name == name), "{name}");
        }
    }
}
