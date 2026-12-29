use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use super::*;

fn account() -> Account {
    Account::new("http://music.local:4040", "ana")
}

fn song(n: u32) -> Song {
    Song {
        id: SongId(format!("s{n}")),
        title: format!("Tema {n}"),
        artist: Some("Banda".into()),
        album: Some("Disco".into()),
        album_id: Some(AlbumId("al".into())),
        cover: Some(CoverId("c".into())),
        track: Some(n),
        disc: Some(1),
        year: Some(1999),
        duration: Some(Duration::from_secs(200)),
        suffix: Some("flac".into()),
        bit_rate: Some(900),
        replay_gain: ReplayGain {
            track_gain: Some(-6.5),
            track_peak: Some(0.5),
            album_gain: Some(-7.0),
            album_peak: Some(1.0),
            fallback_gain: Some(-3.0),
        },
        artist_id: Some(ArtistId("ar".into())),
        mark: Mark {
            starred: true,
            rating: Some(4),
        },
    }
}

fn snapshot() -> Snapshot {
    let bare = Song {
        artist: None,
        album: None,
        album_id: None,
        cover: None,
        track: None,
        disc: None,
        year: None,
        duration: None,
        suffix: None,
        bit_rate: None,
        replay_gain: ReplayGain::default(),
        artist_id: None,
        mark: Mark::default(),
        ..song(2)
    };
    Snapshot {
        songs: Arc::from([song(1), bare]),
        order: Arc::from([1, 0]),
        current: Some(1),
        position: Duration::from_millis(12_345),
    }
}

#[test]
fn the_address_is_compared_without_secrets_or_a_last_slash() {
    let plain = Account::new("https://host/music", "ana");
    for url in [
        "https://host/music/",
        "https://ana:secreto@host/music", // secret-scan:allow
        "https://host/music?token=secreto",
    ] {
        assert_eq!(Account::new(url, "ana"), plain, "{url}");
    }
    assert_ne!(Account::new("https://host/music", "eva"), plain);
}

#[test]
fn what_is_written_comes_back_for_the_same_account_only() {
    let written = encode(&snapshot(), &account());
    assert_eq!(decode(&written, &account()), Ok(Some(snapshot())));
    let other = Account::new("http://music.local:4040", "eva");
    assert_eq!(decode(&written, &other), Ok(None));
    let other = Account::new("http://other", "ana");
    assert_eq!(decode(&written, &other), Ok(None));
    let text = String::from_utf8(written).expect("text");
    assert!(!text.contains("null,\"title\""), "{text}");
    for secret in ["password", "token", "stream", "&s=", "&t="] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
}

#[test]
fn a_file_without_the_later_fields_still_loads() {
    let header = r#""server":"http://music.local:4040","user":"ana""#;
    let songs = r#"{"id":"1","title":"Uno"},{"id":"2","title":"Dos","rating":9,"starred":"yes"}"#;
    let text = format!(
        r#"{{"version":1,{header},"songs":[{songs}],"order":[0,1],"current":0,"position_ms":0}}"#
    );
    let found = decode(text.as_bytes(), &account()).expect("readable");
    for song in found.expect("ours").songs.iter() {
        assert_eq!((song.mark, &song.artist_id), (Mark::default(), &None));
    }
}

#[test]
fn damaged_or_newer_files_are_told_apart() {
    let header = r#""server":"http://music.local:4040","user":"ana""#;
    for bytes in [
        "".to_owned(),
        "not json".to_owned(),
        r#"{"version":2}"#.to_owned(),
        format!(r#"{{"version":1,{header}}}"#),
        format!(r#"{{"version":1,{header},"songs":[{{}}],"order":[],"position_ms":0}}"#),
        format!(r#"{{"version":1,{header},"songs":[],"order":["x"],"position_ms":0}}"#),
        format!(r#"{{"version":1,{header},"songs":[],"order":[]}}"#),
    ] {
        assert_eq!(
            decode(bytes.as_bytes(), &account()),
            Err(Unreadable),
            "{bytes}"
        );
    }
}

#[test]
fn the_file_is_private_and_replaced_whole() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state").join(FILE);
    write(&path, b"one").expect("write");
    write(&path, b"two").expect("write again");
    assert_eq!(fs::read(&path).expect("read"), b"two");
    let mode = fs::metadata(&path).expect("metadata").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(
        fs::read_dir(dir.path().join("state")).expect("dir").count(),
        1
    );
    // A directory in the way leaves no temporary file behind.
    let taken = dir.path().join("taken");
    fs::create_dir_all(taken.join("inside")).expect("mkdir");
    assert!(write(&taken, b"x").is_err());
    assert_eq!(fs::read_dir(dir.path()).expect("dir").count(), 2);
}

#[test]
fn the_queue_is_kept_from_one_session_to_the_next() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = Some(dir.path().to_path_buf());
    let (mut first, unreadable) = memory(state.clone(), Some(account()));
    assert!(first.saved.is_none() && !unreadable);
    let save = first.save.as_mut().expect("save");
    save(Snapshot::default());
    save(snapshot());
    // Dropping waits for the writing.
    drop(first);
    let (second, unreadable) = memory(state.clone(), Some(account()));
    assert_eq!((second.saved, unreadable), (Some(snapshot()), false));

    fs::write(dir.path().join(FILE), "{").expect("damage");
    let (third, unreadable) = memory(state, Some(account()));
    assert!(third.saved.is_none() && unreadable && third.save.is_some());
}

#[test]
fn what_is_not_a_file_is_not_read_and_nowhere_means_no_memory() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir(dir.path().join(FILE)).expect("mkdir");
    assert_eq!(load(&dir.path().join(FILE), &account()), Err(Unreadable));
    for (dir, account) in [(None, Some(account())), (Some(PathBuf::from("/x")), None)] {
        let (memory, unreadable) = memory(dir, account);
        assert!(memory.save.is_none() && memory.saved.is_none() && !unreadable);
    }
}
