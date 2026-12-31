//! Loading and validation: what gets in, what is skipped and why.

use std::fs;
use std::path::Path;

use super::*;
use crate::tests::{BLUE, CLEAR, GREEN, RED, WHITE, file, png, solid, state, temp};

fn load(root: &Path) -> Library {
    Library::load(Some(root), tuisonic_domain::Lang::Es)
}

fn warnings(root: &Path) -> Vec<String> {
    load(root).warnings
}

/// Exactly one warning, which must name `file` and mention `why`.
fn only_warning(root: &Path, file: &str, why: &str) {
    let found = warnings(root);
    assert_eq!(found.len(), 1, "warnings: {found:?}");
    assert!(found[0].contains(file), "{found:?} should name {file}");
    assert!(found[0].contains(why), "{found:?} should say {why:?}");
}

fn dot(root: &Path) {
    state(root, "dot", "idle", 32, 32, RED);
}

#[test]
fn built_in_titles_and_warnings_follow_the_language() {
    let root = temp();
    fs::create_dir_all(root.path().join("sprites/empty")).unwrap();
    let english = Library::load(Some(root.path()), tuisonic_domain::Lang::En);
    let titles: Vec<_> = english.entries().into_iter().map(|e| e.title).collect();
    assert!(titles.contains(&"Cat".to_owned()), "{titles:?}");
    assert!(titles.contains(&"Neon city".to_owned()), "{titles:?}");
    assert!(
        english.warnings[0].ends_with("idle.png is missing"),
        "{:?}",
        english.warnings
    );
}

#[test]
fn built_in_art_loads_without_warnings() {
    // The same without any personal folder, and with an empty one.
    let root = temp();
    assert!(
        Library::load(None, tuisonic_domain::Lang::Es)
            .warnings
            .is_empty()
    );
    let library = load(root.path());
    assert!(library.warnings.is_empty(), "{:?}", library.warnings);
    assert_eq!(
        library.entries().len(),
        Library::load(None, tuisonic_domain::Lang::Es)
            .entries()
            .len()
    );
    assert!(library.characters.contains_key("gato"));
    assert!(library.characters.contains_key("fantasma"));
    for scene in ["campamento", "casa-lluvia", "castillo-noche", "ciudad-neon"] {
        assert!(library.scenes.contains_key(scene), "missing {scene}");
    }
    let gato = &library.characters["gato"];
    assert!(gato.state(Mood::Idle).is_some());
    assert!(gato.state(Mood::Dance).is_some());
}

#[test]
fn built_in_scenes_have_whole_frames_and_a_sky_map() {
    let root = temp();
    for scene in load(root.path()).scenes.values() {
        assert!(scene.background.frames >= 1);
        assert_eq!(
            scene.open_sky.len(),
            (scene.background.width * scene.background.height) as usize
        );
    }
}

#[test]
fn single_png_is_a_character_named_after_the_file() {
    let root = temp();
    png(&root.path().join("sprites/dot.png"), 32, 32, |_, _| RED);
    let library = load(root.path());
    assert!(library.warnings.is_empty());
    let dot = &library.characters["dot"];
    let idle = dot.state(Mood::Idle).unwrap();
    assert_eq!((idle.width, idle.height, idle.frames), (32, 32, 1));
    assert_eq!(idle.fps, 4.0);
    assert_eq!(idle.beats, 1);
    assert!(dot.state(Mood::Dance).is_none());
    let entry = library.entries.get(&(false, "dot".to_owned())).unwrap();
    assert_eq!(entry.title, "dot");
    assert!(entry.personal);
}

#[test]
fn folder_character_reads_every_state_and_its_toml() {
    let root = temp();
    let dir = root.path().join("sprites/cat");
    for s in ["idle", "dance", "sleep", "offline", "search", "happy"] {
        state(root.path(), "cat", s, 64, 32, WHITE);
    }
    file(
        &dir.join("sprite.toml"),
        b"name = \"Gato\"\ntags = [\"animales\"]\nauthor = \"x\"\nlicense = \"MIT\"\n\
          [idle]\nfps = 2\n[dance]\nbeats = 4\n",
    );
    let library = load(root.path());
    assert!(library.warnings.is_empty(), "{:?}", library.warnings);
    let cat = &library.characters["cat"];
    for mood in [
        Mood::Idle,
        Mood::Dance,
        Mood::Sleep,
        Mood::Offline,
        Mood::Search,
        Mood::Happy,
    ] {
        let anim = cat.state(mood).unwrap();
        assert_eq!((anim.width, anim.height, anim.frames), (32, 32, 2));
    }
    assert_eq!(cat.state(Mood::Idle).unwrap().fps, 2.0);
    assert_eq!(cat.state(Mood::Dance).unwrap().beats, 4);
    assert_eq!(cat.state(Mood::Sleep).unwrap().beats, 1);
    let entry = library.entries.get(&(false, "cat".to_owned())).unwrap();
    assert_eq!(entry.title, "Gato");
    assert_eq!(entry.tags, ["animales"]);
}

#[test]
fn strip_width_is_guessed_or_given() {
    let root = temp();
    png(
        &root.path().join("sprites/three/idle.png"),
        96,
        32,
        |_, _| RED,
    );
    png(
        &root.path().join("sprites/wide/idle.png"),
        40,
        32,
        |_, _| RED,
    );
    png(
        &root.path().join("sprites/given/idle.png"),
        32,
        32,
        |_, _| RED,
    );
    file(
        &root.path().join("sprites/given/sprite.toml"),
        b"frame_width = 16\n",
    );
    let library = load(root.path());
    assert!(library.warnings.is_empty(), "{:?}", library.warnings);
    let three = library.characters["three"].state(Mood::Idle).unwrap();
    assert_eq!((three.width, three.frames), (32, 3));
    let wide = library.characters["wide"].state(Mood::Idle).unwrap();
    assert_eq!((wide.width, wide.frames), (40, 1));
    let given = library.characters["given"].state(Mood::Idle).unwrap();
    assert_eq!((given.width, given.frames), (16, 2));
}

#[test]
fn timing_is_clamped_and_nan_falls_back_to_four() {
    let root = temp();
    dot(root.path());
    for s in ["dance", "sleep", "search", "happy"] {
        state(root.path(), "dot", s, 32, 32, BLUE);
    }
    file(
        &root.path().join("sprites/dot/sprite.toml"),
        b"[idle]\nfps = 1000\n[dance]\nbeats = 0\n[sleep]\nfps = -3\n\
          [search]\nfps = nan\n[happy]\nbeats = 1000\n",
    );
    let library = load(root.path());
    assert!(library.warnings.is_empty(), "{:?}", library.warnings);
    let dot = &library.characters["dot"];
    assert_eq!(dot.state(Mood::Idle).unwrap().fps, 60.0);
    assert_eq!(dot.state(Mood::Sleep).unwrap().fps, 0.0);
    assert_eq!(dot.state(Mood::Search).unwrap().fps, 4.0);
    assert_eq!(dot.state(Mood::Dance).unwrap().fps, 4.0);
    assert_eq!(dot.state(Mood::Dance).unwrap().beats, 1);
    assert_eq!(dot.state(Mood::Happy).unwrap().beats, 64);
}

#[test]
fn personal_scene_folder_overrides_built_in_and_is_marked_personal() {
    let root = temp();
    solid(
        &root.path().join("scenes/campamento/background.png"),
        40,
        20,
        GREEN,
    );
    let library = load(root.path());
    assert!(library.warnings.is_empty(), "{:?}", library.warnings);
    let scene = &library.scenes["campamento"];
    assert_eq!(scene.background.pixel(0, 0, 0), GREEN);
    let campamento: Vec<&Entry> = library
        .entries
        .values()
        .filter(|e| e.name == "campamento")
        .collect();
    assert_eq!(campamento.len(), 1);
    assert!(campamento[0].personal);
}

#[test]
fn personal_character_replaces_the_built_in_one_of_the_same_name() {
    let root = temp();
    state(root.path(), "gato", "idle", 32, 32, RED);
    let library = load(root.path());
    let gato = &library.characters["gato"];
    assert_eq!(gato.state(Mood::Idle).unwrap().pixel(0, 0, 0), RED);
    // Only the personal files are used: the built-in dance is not mixed in.
    assert!(gato.state(Mood::Dance).is_none());
    assert!(library.entries[&(false, "gato".to_owned())].personal);
}

#[test]
fn scene_folder_reads_layers_toml_and_sky() {
    let root = temp();
    let dir = root.path().join("scenes/castillo");
    png(&dir.join("background.png"), 160, 90, |x, y| {
        if x < 80 {
            RED
        } else {
            [x as u8, y as u8, 0, 255]
        }
    });
    solid(&dir.join("lights.png"), 160, 90, WHITE);
    solid(&dir.join("foreground.png"), 160, 90, BLUE);
    file(
        &dir.join("scene.toml"),
        b"name = \"Castillo\"\ntags = [\"noche\"]\neffects = [\"rain\", \"stars\"]\n\
          sky = \"#0b1026\"\nground = 60\nauthor = \"x\"\nlicense = \"MIT\"\n\
          [lights]\nreact = \"beat\"\n[background]\nframe_width = 80\nfps = 2\n",
    );
    let library = load(root.path());
    assert!(library.warnings.is_empty(), "{:?}", library.warnings);
    let scene = &library.scenes["castillo"];
    assert_eq!((scene.background.width, scene.background.frames), (80, 2));
    assert_eq!(scene.background.fps, 2.0);
    assert!(scene.lights.is_some() && scene.foreground.is_some());
    assert!(matches!(scene.react, React::Beat));
    assert_eq!(scene.effects, [Effect::Rain, Effect::Stars]);
    assert_eq!(scene.sky, [0x0b, 0x10, 0x26]);
    assert_eq!(scene.ground, Some(60));
    assert_eq!(scene.open_sky.len(), 80 * 90);
    let entry = library.entries.get(&(true, "castillo".to_owned())).unwrap();
    assert_eq!(entry.title, "Castillo");
    assert_eq!(entry.tags, ["noche"]);
}

#[test]
fn scene_without_toml_takes_its_sky_from_the_top_left_pixel() {
    let root = temp();
    solid(&root.path().join("scenes/plain/background.png"), 8, 4, BLUE);
    let library = load(root.path());
    let scene = &library.scenes["plain"];
    assert_eq!(scene.sky, [0, 0, 255]);
    assert!(scene.lights.is_none() && scene.foreground.is_none());
    assert!(scene.ground.is_none());
    assert!(matches!(scene.react, React::Steady));
    assert!(scene.effects.is_empty());
    let entry = library.entries.get(&(true, "plain".to_owned())).unwrap();
    assert_eq!(entry.title, "plain");
}

#[test]
fn single_scene_png_is_a_background() {
    let root = temp();
    solid(&root.path().join("scenes/castillo.png"), 8, 4, GREEN);
    let library = load(root.path());
    assert!(library.warnings.is_empty());
    assert_eq!(library.scenes["castillo"].background.pixel(0, 3, 3), GREEN);
}

#[test]
fn open_sky_is_the_colours_of_the_top_row_and_upper_sides() {
    let root = temp();
    // Top row blue; the upper half of both sides blue; the bottom-left corner
    // green, which is only below the sides' upper half, so it is not sky.
    png(
        &root.path().join("scenes/sky/background.png"),
        4,
        4,
        |x, y| {
            if y == 0 || ((x == 0 || x == 3) && y < 2) {
                BLUE
            } else if x == 0 && y == 3 {
                GREEN
            } else {
                RED
            }
        },
    );
    let library = load(root.path());
    let open = &library.scenes["sky"].open_sky;
    assert!(open[0..4].iter().all(|&b| b), "top row");
    assert!(open[4 + 3], "upper side");
    assert!(!open[4 * 2], "red below the sky colours");
    assert!(
        !open[4 * 3],
        "green corner below the upper half of the sides"
    );
}

#[test]
fn a_broken_state_is_skipped_and_the_rest_of_the_character_loads() {
    let root = temp();
    dot(root.path());
    file(
        &root.path().join("sprites/dot/dance.png"),
        b"not a png at all",
    );
    let library = load(root.path());
    only_warning(root.path(), "dance.png", "no es un PNG válido");
    assert!(library.characters.contains_key("dot"));
    assert!(library.characters["dot"].state(Mood::Idle).is_some());
    assert!(library.characters["dot"].state(Mood::Dance).is_none());
}

#[test]
fn a_broken_idle_drops_the_character_with_a_warning() {
    let root = temp();
    file(&root.path().join("sprites/dot/idle.png"), b"not a png");
    state(root.path(), "other", "idle", 32, 32, RED);
    let library = load(root.path());
    only_warning(root.path(), "idle.png", "no es un PNG válido");
    assert!(!library.characters.contains_key("dot"));
    assert!(library.characters.contains_key("other"));
}

#[test]
fn a_size_mismatch_skips_only_that_state() {
    let root = temp();
    dot(root.path());
    state(root.path(), "dot", "dance", 32, 16, BLUE);
    only_warning(
        root.path(),
        "dance.png",
        "el cuadro no mide lo mismo que en idle",
    );
    assert!(
        load(root.path()).characters["dot"]
            .state(Mood::Dance)
            .is_none()
    );
}

#[test]
fn a_broken_lights_layer_is_skipped_and_the_scene_loads() {
    let root = temp();
    solid(&root.path().join("scenes/x/background.png"), 40, 20, BLUE);
    solid(&root.path().join("scenes/x/lights.png"), 40, 10, WHITE);
    only_warning(root.path(), "lights.png", "no mide lo mismo que el fondo");
    let library = load(root.path());
    assert!(library.scenes["x"].lights.is_none());
}

#[test]
fn too_tall_sprite_is_out_of_range() {
    let root = temp();
    state(root.path(), "tall", "idle", 32, 258, RED);
    only_warning(root.path(), "idle.png", "tamaño 32×258 fuera de rango");
}

#[test]
fn a_detailed_character_may_have_a_long_strip_for_every_state() {
    let root = temp();
    for (state_name, _) in STATES {
        state(root.path(), "big", state_name, 200 * 8, 200, RED);
    }
    let library = load(root.path());
    assert!(library.warnings.is_empty(), "{:?}", library.warnings);
    for (_, mood) in STATES {
        let anim = library.characters["big"].state(mood).unwrap();
        assert_eq!((anim.width, anim.height, anim.frames), (200, 200, 8));
    }
}

#[test]
fn a_whole_strip_has_a_limit_too() {
    // The largest character may have every frame, the largest scene only 9.
    let root = temp();
    state(root.path(), "max", "idle", 256 * 32, 256, RED);
    assert!(warnings(root.path()).is_empty());
    let root = temp();
    solid(
        &root.path().join("scenes/x/background.png"),
        640 * 10,
        360,
        BLUE,
    );
    only_warning(root.path(), "background.png", "fuera de rango");
}

#[test]
fn whole_growth_shares_the_pixels() {
    let root = temp();
    png(&root.path().join("sprites/k/idle.png"), 4, 2, |x, y| {
        [x as u8, y as u8, 0, 255]
    });
    let library = load(root.path());
    let idle = library.characters["k"].state(Mood::Idle).unwrap();
    let big = idle.resized_sharp(6, 6).resized(12, 12);
    assert!(Arc::ptr_eq(&idle.pixels, &big.pixels));
    for (frame, y, x) in
        (0..2).flat_map(|f| (0..12).flat_map(move |y| (0..12).map(move |x| (f, y, x))))
    {
        assert_eq!(big.pixel(frame, x, y), idle.pixel(frame, x / 6, y / 6));
    }
}

#[test]
fn too_wide_for_thirty_two_frames_is_out_of_range() {
    let root = temp();
    state(root.path(), "wide", "idle", 256 * 32 + 2, 2, RED);
    only_warning(root.path(), "idle.png", "fuera de rango");
}

#[test]
fn odd_height_is_refused() {
    let root = temp();
    state(root.path(), "odd", "idle", 32, 31, RED);
    only_warning(root.path(), "idle.png", "el alto (31) tiene que ser par");
}

#[test]
fn frame_width_must_divide_the_strip() {
    let root = temp();
    dot(root.path());
    file(
        &root.path().join("sprites/dot/sprite.toml"),
        b"frame_width = 24\n",
    );
    only_warning(
        root.path(),
        "idle.png",
        "no es múltiplo del ancho de cuadro (24)",
    );
}

#[test]
fn zero_frame_width_is_refused() {
    let root = temp();
    dot(root.path());
    file(
        &root.path().join("sprites/dot/sprite.toml"),
        b"frame_width = 0\n",
    );
    only_warning(root.path(), "idle.png", "ancho de cuadro (0)");
}

#[test]
fn frame_wider_than_the_limit_is_refused() {
    let root = temp();
    state(root.path(), "big", "idle", 512, 32, RED);
    file(
        &root.path().join("sprites/big/sprite.toml"),
        b"frame_width = 512\n",
    );
    only_warning(
        root.path(),
        "idle.png",
        "cuadro de 512×32: el ancho máximo es 256",
    );
}

#[test]
fn more_than_thirty_two_frames_is_refused() {
    let root = temp();
    state(root.path(), "many", "idle", 264, 8, RED);
    file(
        &root.path().join("sprites/many/sprite.toml"),
        b"frame_width = 8\n",
    );
    only_warning(root.path(), "idle.png", "33 cuadros: el máximo es 32");
}

#[test]
fn file_over_eight_megabytes_is_refused_before_decoding() {
    let root = temp();
    let big = vec![0u8; 8 * 1024 * 1024 + 1];
    file(&root.path().join("sprites/huge/idle.png"), &big);
    only_warning(root.path(), "idle.png", "pesa más de 8 MB");
}

#[test]
fn unknown_toml_key_names_the_line_and_drops_the_item() {
    let root = temp();
    dot(root.path());
    file(
        &root.path().join("sprites/dot/sprite.toml"),
        b"name = \"Dot\"\nbogus = 1\n",
    );
    let library = load(root.path());
    let found = library.warnings;
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("sprite.toml"), "{found:?}");
    assert!(found[0].contains("línea 2"), "{found:?}");
    assert!(found[0].contains("clave desconocida"), "{found:?}");
    assert!(!library.characters.contains_key("dot"));
}

#[test]
fn toml_that_is_not_utf8_is_refused() {
    let root = temp();
    dot(root.path());
    file(
        &root.path().join("sprites/dot/sprite.toml"),
        &[0xff, 0xfe, 0x00],
    );
    only_warning(root.path(), "sprite.toml", "no es texto UTF-8");
}

#[test]
fn unknown_enum_value_is_refused() {
    let root = temp();
    solid(&root.path().join("scenes/x/background.png"), 8, 4, BLUE);
    file(
        &root.path().join("scenes/x/scene.toml"),
        b"effects = [\"tornado\"]\n",
    );
    only_warning(root.path(), "scene.toml", "valor desconocido");
}

#[test]
fn bad_colours_are_refused() {
    for bad in ["\"#12345\"", "\"red\"", "\"#ggggggg\"", "\"0b1026\""] {
        let root = temp();
        solid(&root.path().join("scenes/x/background.png"), 8, 4, BLUE);
        file(
            &root.path().join("scenes/x/scene.toml"),
            format!("sky = {bad}\n").as_bytes(),
        );
        only_warning(root.path(), "scene.toml", "color inválido");
    }
}

#[test]
fn colour_with_hash_parses_to_rgb() {
    assert_eq!(parse_colour("#0b1026"), Some([0x0b, 0x10, 0x26]));
    assert_eq!(parse_colour("#FFFFFF"), Some([255, 255, 255]));
    assert_eq!(parse_colour("0b1026"), None);
}

#[test]
fn character_without_idle_is_refused() {
    let root = temp();
    state(root.path(), "cat", "dance", 32, 32, RED);
    only_warning(root.path(), "cat", "falta idle.png");
}

#[test]
fn empty_character_folder_is_refused_as_missing_idle() {
    let root = temp();
    fs::create_dir_all(root.path().join("sprites/empty")).unwrap();
    only_warning(root.path(), "empty", "falta idle.png");
}

#[test]
fn scene_without_background_is_refused() {
    let root = temp();
    solid(&root.path().join("scenes/nobg/lights.png"), 8, 4, WHITE);
    only_warning(root.path(), "nobg", "falta background.png");
}

#[test]
fn ground_below_the_background_is_refused() {
    let root = temp();
    solid(&root.path().join("scenes/x/background.png"), 40, 30, BLUE);
    file(&root.path().join("scenes/x/scene.toml"), b"ground = 30\n");
    only_warning(root.path(), "scene.toml", "ground cae fuera del fondo");
}

#[test]
fn scene_background_taller_than_360_is_refused() {
    let root = temp();
    solid(
        &root.path().join("scenes/tall/background.png"),
        4,
        362,
        BLUE,
    );
    only_warning(root.path(), "background.png", "fuera de rango");
}

#[test]
fn folder_and_single_png_with_one_name_keeps_the_folder() {
    let root = temp();
    dot(root.path());
    solid(&root.path().join("sprites/dot.png"), 16, 16, GREEN);
    let library = load(root.path());
    only_warning(root.path(), "dot.png", "nombre repetido, gana la carpeta");
    assert_eq!(
        library.characters["dot"].state(Mood::Idle).unwrap().width,
        32
    );
}

#[test]
fn unknown_png_name_inside_a_folder_is_warned_but_loads() {
    let root = temp();
    dot(root.path());
    solid(&root.path().join("sprites/dot/extra.png"), 4, 4, GREEN);
    only_warning(root.path(), "extra.png", "nombre desconocido, no se usa");
    assert!(load(root.path()).characters.contains_key("dot"));
}

#[test]
fn files_that_are_not_art_are_ignored_quietly() {
    let root = temp();
    dot(root.path());
    file(&root.path().join("sprites/notes.txt"), b"hola");
    file(&root.path().join("sprites/dot/README.md"), b"hola");
    file(&root.path().join("sprites/.hidden.png"), &[0]);
    fs::create_dir_all(root.path().join("sprites/.git")).unwrap();
    file(&root.path().join("sprites/dot/.DS_Store"), &[0]);
    let found = warnings(root.path());
    assert!(found.is_empty(), "{found:?}");
    assert!(load(root.path()).characters.contains_key("dot"));
}

#[test]
fn a_directory_named_like_a_state_is_skipped_with_a_warning() {
    let root = temp();
    dot(root.path());
    fs::create_dir_all(root.path().join("sprites/dot/dance.png")).unwrap();
    only_warning(root.path(), "dance.png", "no es un archivo");
    assert!(load(root.path()).characters.contains_key("dot"));
}

#[test]
fn a_missing_personal_folder_is_fine_and_an_empty_one_too() {
    let root = temp();
    assert!(warnings(&root.path().join("nowhere")).is_empty());
    fs::create_dir_all(root.path().join("sprites")).unwrap();
    fs::create_dir_all(root.path().join("scenes")).unwrap();
    assert!(warnings(root.path()).is_empty());
}

#[test]
fn a_personal_folder_that_cannot_be_listed_is_reported() {
    let root = temp();
    file(&root.path().join("sprites"), b"not a folder");
    only_warning(root.path(), "sprites", "no se puede leer la carpeta");
}

#[cfg(unix)]
#[test]
fn a_broken_symlink_and_a_symlink_to_a_folder_are_reported() {
    use std::os::unix::fs::symlink;
    let root = temp();
    dot(root.path());
    symlink(
        root.path().join("nothing"),
        root.path().join("sprites/dot/dance.png"),
    )
    .unwrap();
    only_warning(root.path(), "dance.png", "no se puede leer");

    let other = temp();
    fs::create_dir_all(other.path().join("real")).unwrap();
    let root = temp();
    dot(root.path());
    symlink(
        other.path().join("real"),
        root.path().join("sprites/dot/sleep.png"),
    )
    .unwrap();
    only_warning(root.path(), "sleep.png", "no es un archivo");
}

#[cfg(unix)]
#[test]
fn names_that_are_not_utf8_are_reported_and_ignored_inside_folders() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let root = temp();
    file(
        &root
            .path()
            .join("sprites")
            .join(OsStr::from_bytes(b"\xff.png")),
        &[0],
    );
    dot(root.path());
    file(
        &root
            .path()
            .join("sprites/dot")
            .join(OsStr::from_bytes(b"\xfe.png")),
        &[0],
    );
    let library = load(root.path());
    only_warning(root.path(), "\u{fffd}.png", "el nombre no es UTF-8");
    assert!(library.characters.contains_key("dot"));
}

#[test]
fn entries_are_sorted_by_title_within_each_kind() {
    let root = temp();
    state(root.path(), "b", "idle", 32, 32, RED);
    file(
        &root.path().join("sprites/b/sprite.toml"),
        b"name = \"Zeta\"\n",
    );
    state(root.path(), "a", "idle", 32, 32, RED);
    file(
        &root.path().join("sprites/a/sprite.toml"),
        b"name = \"alfa\"\n",
    );
    let library = load(root.path());
    let personal: Vec<String> = library
        .entries()
        .iter()
        .filter(|e| e.personal && e.kind == Kind::Character)
        .map(|e| e.title.clone())
        .collect();
    assert_eq!(personal, ["alfa", "Zeta"]);
}

#[test]
fn anim_rows_outside_the_strip_are_transparent() {
    let root = temp();
    dot(root.path());
    let library = load(root.path());
    let idle = library.characters["dot"].state(Mood::Idle).unwrap();
    assert_eq!(idle.pixel(0, 0, 100), CLEAR);
    assert_eq!(idle.pixel(0, 0, 0), RED);
}

#[test]
fn resized_averages_opaque_pixels_and_drops_mostly_clear_blocks() {
    let root = temp();
    // 2×2 block: three red pixels and one clear.
    png(&root.path().join("sprites/k/idle.png"), 2, 2, |x, y| {
        if x == 1 && y == 1 { CLEAR } else { RED }
    });
    let library = load(root.path());
    let idle = library.characters["k"].state(Mood::Idle).unwrap();
    assert_eq!(idle.resized(1, 1).pixel(0, 0, 0), RED);
    assert_eq!(idle.resized(2, 2).pixel(0, 0, 0), RED);

    // Half red, half green, all opaque: the average is kept.
    png(&root.path().join("sprites/m/idle.png"), 2, 2, |x, _| {
        if x == 0 { RED } else { GREEN }
    });
    let library = load(root.path());
    let mixed = library.characters["m"].state(Mood::Idle).unwrap();
    assert_eq!(mixed.resized(1, 1).pixel(0, 0, 0), [127, 127, 0, 255]);

    // One opaque pixel of four: the block is clear.
    png(&root.path().join("sprites/c/idle.png"), 2, 2, |x, y| {
        if x == 0 && y == 0 { RED } else { CLEAR }
    });
    let library = load(root.path());
    let clear = library.characters["c"].state(Mood::Idle).unwrap();
    assert_eq!(clear.resized(1, 1).pixel(0, 0, 0), CLEAR);
}

#[test]
fn frame_at_follows_the_clock_and_wraps() {
    let anim = Anim {
        width: 1,
        height: 2,
        frames: 2,
        fps: 4.0,
        beats: 1,
        pixels: Arc::new(vec![[0; 4]; 4]),
        zoom: 1,
    };
    assert_eq!(anim.frame_at(0.0), 0);
    assert_eq!(anim.frame_at(0.25), 1);
    assert_eq!(anim.frame_at(0.5), 0);
    assert_eq!(anim.frame_at(-1.0), 0);
}
