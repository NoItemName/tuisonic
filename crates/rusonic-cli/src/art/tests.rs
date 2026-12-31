//! Tests of `art`: the output of each action, in both languages.

use std::fs;
use std::path::{Path, PathBuf};

use rusonic_cli_domain::Lang;
use tempfile::TempDir;

use super::{Action, run};

/// A real character frame, copied into the folders the tests build.
fn sample() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sprites/gato/idle.png");
    fs::read(path).unwrap()
}

/// A personal character `name` in a new folder, with a valid `idle.png`.
fn personal(root: &Path, name: &str) {
    let dir = root.join("sprites").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("idle.png"), sample()).unwrap();
}

/// Runs `action` and returns its result and what it printed.
fn output(action: &Action, personal: Option<PathBuf>, lang: Lang) -> (bool, String) {
    let mut out = Vec::new();
    let result = run(action, personal, lang, &mut out);
    (result.is_ok(), String::from_utf8(out).unwrap())
}

fn check(folder: Option<&Path>) -> Action {
    Action::Check {
        folder: folder.map(Path::to_path_buf),
    }
}

fn preview(name: &str) -> Action {
    Action::Preview {
        name: name.to_owned(),
    }
}

#[test]
fn list_names_the_built_in_art_in_the_language_asked() {
    let (ok, text) = output(&Action::List, None, Lang::Es);
    assert!(ok);
    assert!(text.starts_with("Personajes\n"));
    assert!(text.contains("  gato: Gato (integrado)"));
    assert!(text.contains("Escenas\n"));
    assert!(text.contains("casa-lluvia"));

    let (_, text) = output(&Action::List, None, Lang::En);
    assert!(text.starts_with("Characters\n"));
    assert!(text.contains("  gato: Cat (built-in)"));
    assert!(text.contains("Scenes\n"));
}

#[test]
fn list_marks_the_users_own_art() {
    let root = TempDir::new().unwrap();
    personal(root.path(), "mio");
    let (ok, text) = output(&Action::List, Some(root.path().to_path_buf()), Lang::Es);
    assert!(ok);
    assert!(text.contains("  mio: mio (personal)"));
}

#[test]
fn check_of_a_valid_folder_succeeds() {
    let root = TempDir::new().unwrap();
    personal(root.path(), "mio");
    let (ok, text) = output(&check(Some(root.path())), None, Lang::Es);
    assert!(ok);
    assert_eq!(text, "Sin problemas: 1 personajes y 0 escenas\n");

    let (ok, text) = output(&check(Some(root.path())), None, Lang::En);
    assert!(ok);
    assert_eq!(text, "No problems: 1 characters and 0 scenes\n");
}

#[test]
fn check_reports_each_broken_file_and_fails() {
    let root = TempDir::new().unwrap();
    let dir = root.path().join("sprites/roto");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("idle.png"), b"not a png").unwrap();
    let (ok, text) = output(&check(Some(root.path())), None, Lang::Es);
    assert!(!ok);
    assert!(text.starts_with("aviso: "));
    assert!(text.contains("roto"));
    assert!(text.contains("no es un PNG válido"));

    let (_, text) = output(&check(Some(root.path())), None, Lang::En);
    assert!(text.starts_with("warning: "));
    assert!(text.contains("not a valid PNG"));
}

#[test]
fn check_without_a_folder_uses_the_users_one() {
    let root = TempDir::new().unwrap();
    personal(root.path(), "mio");
    let (ok, text) = output(&check(None), Some(root.path().to_path_buf()), Lang::Es);
    assert!(ok);
    assert!(text.contains("Sin problemas"));
}

#[test]
fn check_without_any_folder_is_an_error() {
    let (ok, text) = output(&check(None), None, Lang::Es);
    assert!(!ok);
    assert!(text.is_empty());
    let (ok, _) = output(&check(None), None, Lang::En);
    assert!(!ok);
}

#[test]
fn check_of_a_missing_folder_is_an_error() {
    let root = TempDir::new().unwrap();
    let missing = root.path().join("nope");
    let (ok, text) = output(&check(Some(&missing)), None, Lang::Es);
    assert!(!ok);
    assert!(text.is_empty());
}

#[test]
fn preview_draws_a_known_name_and_fails_for_an_unknown_one() {
    let (ok, text) = output(&preview("gato"), None, Lang::Es);
    assert!(ok);
    assert_eq!(text.lines().count(), 24);
    assert!(text.contains("\x1b[38;2;"));

    let (ok, text) = output(&preview("nadie"), None, Lang::Es);
    assert!(!ok);
    assert!(text.is_empty());
}

#[test]
fn preview_shows_the_problems_of_the_users_folder_first() {
    let root = TempDir::new().unwrap();
    let dir = root.path().join("sprites/roto");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("idle.png"), b"not a png").unwrap();
    let (ok, text) = output(&preview("gato"), Some(root.path().to_path_buf()), Lang::Es);
    assert!(ok);
    assert!(text.starts_with("aviso: "));
    assert!(text.contains("\x1b[38;2;"));
}
