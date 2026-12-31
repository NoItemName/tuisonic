use super::*;

const KINDS: [Kind; 3] = [Kind::Config, Kind::Data, Kind::State];

fn home() -> Option<PathBuf> {
    Some("/home/ana".into())
}

fn found(macos: bool, value: Option<&str>, home: Option<PathBuf>) -> Vec<Option<PathBuf>> {
    KINDS
        .iter()
        .map(|&kind| {
            let env = |name: &str| {
                assert_eq!(name, kind.xdg().0);
                value.map(OsString::from)
            };
            locate(kind, APP, macos, env, home.clone())
        })
        .collect()
}

fn paths(list: [&str; 3]) -> Vec<Option<PathBuf>> {
    list.iter().map(|p| Some(PathBuf::from(p))).collect()
}

#[test]
fn without_variables_everything_is_under_the_home() {
    let expected = paths([
        "/home/ana/.config/rusonic-cli",
        "/home/ana/.local/share/rusonic-cli",
        "/home/ana/.local/state/rusonic-cli",
    ]);
    assert_eq!(found(false, None, home()), expected);
    // Neither an empty nor a relative value counts.
    assert_eq!(found(false, Some(""), home()), expected);
    assert_eq!(found(false, Some("some/dir"), home()), expected);
}

#[test]
fn a_variable_wins_and_needs_no_home() {
    let expected = paths(["/x/rusonic-cli"; 3]);
    assert_eq!(found(false, Some("/x"), home()), expected);
    assert_eq!(found(false, Some("/x"), None), expected);
}

#[test]
fn macos_uses_the_library() {
    let expected = paths(["/home/ana/Library/Application Support/rusonic-cli"; 3]);
    assert_eq!(found(true, Some("/x"), home()), expected);
}

#[test]
fn without_a_home_there_is_no_place() {
    for home in [None, Some(PathBuf::new())] {
        assert_eq!(found(false, None, home.clone()), [None, None, None]);
        assert_eq!(found(true, None, home), [None, None, None]);
    }
}

#[test]
fn the_old_name_is_found_under_the_same_roots() {
    let old = |kind: Kind| locate(kind, LEGACY_APP, false, |_| None, home());
    assert_eq!(
        old(Kind::State),
        Some(PathBuf::from("/home/ana/.local/state/airsonic-cli"))
    );
    assert_eq!(
        old(Kind::Config),
        Some(PathBuf::from("/home/ana/.config/airsonic-cli"))
    );
}

/// A scratch directory for the copy tests; removed when dropped.
fn scratch() -> tempfile::TempDir {
    tempfile::tempdir().expect("temporary directory")
}

#[test]
fn a_missing_new_folder_gets_a_copy_of_the_old_tree() {
    use std::os::unix::fs::PermissionsExt;

    let root = scratch();
    let old = root.path().join("airsonic-cli");
    fs::create_dir_all(old.join("sprites/nested")).expect("old tree");
    fs::write(old.join("config.toml"), "volume = 5\n").expect("file");
    fs::write(old.join("sprites/nested/a.png"), b"png").expect("file");
    let queue = old.join("queue.json");
    fs::write(&queue, "{}").expect("file");
    fs::set_permissions(&queue, fs::Permissions::from_mode(0o600)).expect("mode");

    let new = root.path().join("rusonic-cli");
    copy_tree_if_missing(&old, &new).expect("copy");

    assert_eq!(
        fs::read_to_string(new.join("config.toml")).expect("copied"),
        "volume = 5\n"
    );
    assert_eq!(
        fs::read(new.join("sprites/nested/a.png")).expect("copied"),
        b"png"
    );
    let mode = fs::metadata(new.join("queue.json"))
        .expect("copied")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "queue.json must stay private");
    // The old folder stays where it was, and no partial copy is left behind.
    assert!(old.join("config.toml").is_file());
    assert!(!root.path().join("rusonic-cli.partial").exists());
}

#[test]
fn an_existing_new_folder_is_left_alone() {
    let root = scratch();
    let old = root.path().join("airsonic-cli");
    fs::create_dir_all(&old).expect("old");
    fs::write(old.join("config.toml"), "old = true\n").expect("file");
    let new = root.path().join("rusonic-cli");
    fs::create_dir_all(&new).expect("new");
    fs::write(new.join("config.toml"), "new = true\n").expect("file");

    copy_tree_if_missing(&old, &new).expect("nothing to do");

    assert_eq!(
        fs::read_to_string(new.join("config.toml")).expect("kept"),
        "new = true\n"
    );
    assert!(!new.join("queue.json").exists());
}

#[test]
fn an_empty_new_folder_also_counts_as_present() {
    let root = scratch();
    let old = root.path().join("airsonic-cli");
    fs::create_dir_all(&old).expect("old");
    fs::write(old.join("config.toml"), "old = true\n").expect("file");
    let new = root.path().join("rusonic-cli");
    fs::create_dir_all(&new).expect("new");

    copy_tree_if_missing(&old, &new).expect("nothing to do");
    assert!(fs::read_dir(&new).expect("read").next().is_none());
}

#[test]
fn a_missing_old_folder_copies_nothing() {
    let root = scratch();
    let new = root.path().join("rusonic-cli");
    copy_tree_if_missing(&root.path().join("airsonic-cli"), &new).expect("nothing");
    assert!(!new.exists());
}

#[test]
fn a_second_run_changes_nothing() {
    let root = scratch();
    let old = root.path().join("airsonic-cli");
    fs::create_dir_all(&old).expect("old");
    fs::write(old.join("config.toml"), "one\n").expect("file");
    let new = root.path().join("rusonic-cli");
    copy_tree_if_missing(&old, &new).expect("first");
    fs::write(new.join("config.toml"), "edited\n").expect("edit");
    copy_tree_if_missing(&old, &new).expect("second");
    assert_eq!(
        fs::read_to_string(new.join("config.toml")).expect("kept"),
        "edited\n"
    );
}
