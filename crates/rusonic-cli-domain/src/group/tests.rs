use super::*;
use crate::FolderId;

fn folder(id: &str, name: &str) -> Folder {
    Folder {
        id: FolderId(id.into()),
        name: name.into(),
        artist: None,
        cover: None,
        mark: Default::default(),
    }
}

fn names(folders: &[Folder]) -> Vec<&str> {
    folders.iter().map(|f| f.name.as_str()).collect()
}

#[test]
fn the_primary_artist_is_cut_at_each_separator() {
    assert_eq!(primary_artist("Armin Van Buuren & W&W"), "Armin Van Buuren");
    assert_eq!(
        primary_artist("Armin Van Buuren feat. Malou"),
        "Armin Van Buuren"
    );
    assert_eq!(
        primary_artist("Armin Van Buuren feat Malou"),
        "Armin Van Buuren"
    );
    assert_eq!(
        primary_artist("Armin Van Buuren ft. Malou"),
        "Armin Van Buuren"
    );
    assert_eq!(
        primary_artist("Armin Van Buuren ft Malou"),
        "Armin Van Buuren"
    );
    assert_eq!(primary_artist("Armin Van Buuren, Joa"), "Armin Van Buuren");
    assert_eq!(primary_artist("Armin Van Buuren x Joa"), "Armin Van Buuren");
    assert_eq!(
        primary_artist("Armin Van Buuren vs. Joa"),
        "Armin Van Buuren"
    );
    assert_eq!(
        primary_artist("Armin Van Buuren vs Joa"),
        "Armin Van Buuren"
    );
}

#[test]
fn a_name_without_a_separator_is_its_own_primary_artist() {
    assert_eq!(primary_artist("Cadena Perpetua"), "Cadena Perpetua");
    assert_eq!(primary_artist("Alice In Chains"), "Alice In Chains");
}

#[test]
fn and_does_not_split_a_band_name() {
    assert_eq!(primary_artist("Simon and Garfunkel"), "Simon and Garfunkel");
    assert_eq!(
        primary_artist("Simon and Garfunkel & Friends"),
        "Simon and Garfunkel"
    );
}

#[test]
fn the_first_separator_wins_wherever_it_is_in_the_name() {
    assert_eq!(primary_artist("A & B feat. C"), "A");
    assert_eq!(primary_artist("A, B & C"), "A");
}

#[test]
fn an_empty_head_falls_back_to_the_whole_name() {
    assert_eq!(primary_artist(" & Friends"), " & Friends");
    assert_eq!(primary_artist(" , Joa"), " , Joa");
}

#[test]
fn separators_match_whatever_the_case() {
    assert_eq!(
        primary_artist("Armin Van Buuren FEAT. Malou"),
        "Armin Van Buuren"
    );
    assert_eq!(
        primary_artist("Armin Van Buuren Ft Malou"),
        "Armin Van Buuren"
    );
    assert_eq!(primary_artist("Armin Van Buuren X Joa"), "Armin Van Buuren");
    assert_eq!(
        primary_artist("Armin Van Buuren VS Joa"),
        "Armin Van Buuren"
    );
}

#[test]
fn a_separator_needs_its_spaces() {
    assert_eq!(primary_artist("Max Xavier"), "Max Xavier");
    assert_eq!(primary_artist("Feat Band"), "Feat Band");
}

#[test]
fn non_ascii_names_are_cut_on_the_right_bytes() {
    assert_eq!(primary_artist("Sigur Rós & Jónsi"), "Sigur Rós");
    assert_eq!(primary_artist("Éowyn feat. Ñandú"), "Éowyn");
}

#[test]
fn folders_of_one_artist_sort_together_and_case_variants_are_adjacent() {
    let mut folders = vec![
        folder("1", "Cadena perpetua"),
        folder("2", "Armin Van Buuren, Joa"),
        folder("3", "Alice in Chains"),
        folder("4", "Armin Van Buuren"),
        folder("5", "Cadena Perpetua"),
        folder("6", "Alice In Chains"),
        folder("7", "Armin Van Buuren & W&W"),
    ];
    sort_folders(&mut folders);
    assert_eq!(
        names(&folders),
        [
            "Alice in Chains",
            "Alice In Chains",
            "Armin Van Buuren",
            "Armin Van Buuren & W&W",
            "Armin Van Buuren, Joa",
            "Cadena perpetua",
            "Cadena Perpetua",
        ]
    );
}

#[test]
fn equal_names_are_ordered_by_id() {
    let mut folders = vec![folder("9", "Same"), folder("2", "same")];
    sort_folders(&mut folders);
    let ids: Vec<_> = folders.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["2", "9"]);
}

#[test]
fn each_group_of_two_or_more_is_listed_with_its_length() {
    let mut folders = vec![
        folder("1", "Zebra"),
        folder("2", "Armin Van Buuren, Joa"),
        folder("3", "armin van buuren"),
        folder("4", "Cadena perpetua"),
        folder("5", "Cadena Perpetua"),
        folder("6", "Mute"),
    ];
    sort_folders(&mut folders);
    assert_eq!(
        groups(&folders),
        [
            Group {
                first: 0,
                len: 2,
                artist: "armin van buuren".into(),
            },
            Group {
                first: 2,
                len: 2,
                artist: "Cadena perpetua".into(),
            },
        ]
    );
}

#[test]
fn the_group_spells_the_artist_as_the_first_folder_does() {
    let mut folders = vec![folder("1", "cadena"), folder("2", "Cadena, Joa")];
    sort_folders(&mut folders);
    assert_eq!(groups(&folders)[0].artist, "cadena");
}

#[test]
fn singletons_form_no_group() {
    let mut folders = vec![folder("1", "Alpha"), folder("2", "Beta & Gamma")];
    sort_folders(&mut folders);
    assert!(groups(&folders).is_empty());
    assert!(groups(&[]).is_empty());
}
