use std::fs;

use rusonic_cli_domain::Lang;
use tempfile::TempDir;

use super::*;

const GOOD: &str = "\
name = \" noche \"
bg = \"#000000\"
panel = \"#101010\"
fg = \"#FFFFFF\"
dim = \"#a0b0c0\"
error = \"#ff0000\"
accent = \"#123456\"
";

fn folder(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().unwrap();
    for (name, text) in files {
        fs::write(dir.path().join(name), text).unwrap();
    }
    dir
}

#[test]
fn a_good_file_is_read() {
    let dir = folder(&[("a.toml", GOOD), ("notes.txt", "nada")]);
    let (themes, errors) = load_from(dir.path());
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        themes,
        [ThemeSpec {
            name: "noche".into(),
            bg: [0, 0, 0],
            panel: [16, 16, 16],
            fg: [255, 255, 255],
            dim: [160, 176, 192],
            error: [255, 0, 0],
            accent: [0x12, 0x34, 0x56],
        }]
    );
}

#[test]
fn bad_files_are_skipped_with_a_reason_and_the_rest_are_kept() {
    let colour = |bad: &str| GOOD.replace("#123456", bad);
    let cases = [
        ("syntax", "name = ".to_owned(), "TOML"),
        ("short", colour("#12345"), "`accent`"),
        ("sign", colour("#+12345"), "`accent`"),
        ("word", colour("azul"), "`accent`"),
        ("number", GOOD.replace("\"#000000\"", "0"), "`bg`"),
        ("missing", GOOD.replace("dim =", "other ="), "`dim`"),
        ("unnamed", GOOD.replace("name =", "title ="), "`name`"),
        ("empty", GOOD.replace(" noche ", "  "), "vacío"),
    ];
    for (file, text, reason) in cases {
        let dir = folder(&[("bad.toml", &text), ("good.toml", GOOD)]);
        let (themes, errors) = load_from(dir.path());
        assert_eq!(themes.len(), 1, "{file}");
        assert_eq!(errors.len(), 1, "{file}");
        let spanish = errors[0].message(Lang::Es);
        assert!(spanish.contains("bad.toml"), "{spanish}");
        assert!(spanish.contains(reason), "{file}: {spanish}");
        let english = errors[0].message(Lang::En);
        assert!(english.starts_with("warning:"), "{english}");
    }
}

#[test]
fn a_file_that_is_not_text_is_reported() {
    let dir = folder(&[]);
    fs::write(dir.path().join("raw.toml"), [0xff, 0xfe]).unwrap();
    let (themes, errors) = load_from(dir.path());
    assert!(themes.is_empty());
    assert!(errors[0].message(Lang::Es).contains("no se pudo leer"));
    assert!(errors[0].message(Lang::En).contains("could not be read"));
}

#[test]
fn no_folder_means_no_themes_and_a_file_in_its_place_is_reported() {
    let dir = folder(&[("themes", "")]);
    let (themes, errors) = load_from(&dir.path().join("nothing"));
    assert!(themes.is_empty() && errors.is_empty());
    let (themes, errors) = load_from(&dir.path().join("themes"));
    assert!(themes.is_empty());
    assert_eq!(errors.len(), 1);
}
