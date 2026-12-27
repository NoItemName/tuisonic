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
            locate(kind, macos, env, home.clone())
        })
        .collect()
}

fn paths(list: [&str; 3]) -> Vec<Option<PathBuf>> {
    list.iter().map(|p| Some(PathBuf::from(p))).collect()
}

#[test]
fn without_variables_everything_is_under_the_home() {
    let expected = paths([
        "/home/ana/.config/airsonic-cli",
        "/home/ana/.local/share/airsonic-cli",
        "/home/ana/.local/state/airsonic-cli",
    ]);
    assert_eq!(found(false, None, home()), expected);
    // Neither an empty nor a relative value counts.
    assert_eq!(found(false, Some(""), home()), expected);
    assert_eq!(found(false, Some("some/dir"), home()), expected);
}

#[test]
fn a_variable_wins_and_needs_no_home() {
    let expected = paths(["/x/airsonic-cli"; 3]);
    assert_eq!(found(false, Some("/x"), home()), expected);
    assert_eq!(found(false, Some("/x"), None), expected);
}

#[test]
fn macos_uses_the_library() {
    let expected = paths(["/home/ana/Library/Application Support/airsonic-cli"; 3]);
    assert_eq!(found(true, Some("/x"), home()), expected);
}

#[test]
fn without_a_home_there_is_no_place() {
    for home in [None, Some(PathBuf::new())] {
        assert_eq!(found(false, None, home.clone()), [None, None, None]);
        assert_eq!(found(true, None, home), [None, None, None]);
    }
}
