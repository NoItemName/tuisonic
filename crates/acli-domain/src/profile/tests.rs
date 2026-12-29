use super::ServerProfile;

fn speaking(version: &str) -> ServerProfile {
    ServerProfile {
        api_version: Some(version.into()),
        ..ServerProfile::default()
    }
}

#[test]
fn an_old_api_lacks_what_came_later() {
    let old = speaking("1.7.0");
    assert!(old.scrobble() && !old.favorites() && !old.play_queue());
    let newer = speaking("1.12.0");
    assert!(newer.favorites() && newer.play_queue());
    assert!(!speaking("1.4.0").scrobble());
}

#[test]
fn an_unreadable_version_is_not_held_against_the_server() {
    for version in ["", "1", "x.y"] {
        assert!(speaking(version).play_queue(), "{version}");
    }
}
