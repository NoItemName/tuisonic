//! Writing playlists against a server that behaves like the real ones, quirks
//! included. What matters most is that no song is ever lost.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};

use rusonic_cli_domain::{
    MusicSource, PlaylistEdit, PlaylistId, PlaylistJob, PlaylistNow, PlaylistReport,
    PlaylistResult, SongId, SourceError,
};
use rusonic_cli_subsonic::SubsonicSource;
use common::*;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

#[derive(Clone)]
struct List {
    id: u32,
    name: String,
    owner: String,
    songs: Vec<String>,
    /// Entries counted but not shown: missing from the library.
    missing: usize,
}

/// What this server does differently.
#[derive(Clone, Copy, Default)]
struct Quirks {
    /// rusonic: says yes to `songIdToAdd` and `songIndexToRemove`.
    ignores_edits: bool,
    /// Says yes to everything and does nothing.
    ignores_writes: bool,
    /// `createPlaylist` answers with the playlist.
    returns_created: bool,
    /// Reads forms; otherwise `POST` is refused.
    takes_forms: bool,
    /// Drops the last song of every rewrite.
    drops_one: bool,
    /// Applies the write and then answers with an error.
    fails_after_writing: bool,
    /// Refuses writes.
    refuses: bool,
    /// Stops answering reads once something was written.
    breaks_after_writing: bool,
}

type Params = Vec<(String, String)>;

#[derive(Default)]
struct Store {
    lists: Vec<List>,
    quirks: Quirks,
    /// Every write received: method, endpoint and parameters.
    writes: Vec<(String, String, Params)>,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Store>>);

fn json(value: serde_json::Value) -> ResponseTemplate {
    let mut answer = serde_json::json!({"status": "ok"});
    if let (Some(into), Some(from)) = (answer.as_object_mut(), value.as_object()) {
        into.extend(from.clone());
    }
    body(
        "application/json",
        serde_json::json!({ "subsonic-response": answer }).to_string(),
    )
}

fn describe(list: &List) -> serde_json::Value {
    serde_json::json!({
        "id": list.id.to_string(), "name": list.name, "owner": list.owner,
        "songCount": list.songs.len() + list.missing,
    })
}

fn detail(list: &List) -> serde_json::Value {
    let mut out = describe(list);
    let entries: Vec<_> = list
        .songs
        .iter()
        .map(|id| serde_json::json!({"id": id, "title": id}))
        .collect();
    out["entry"] = entries.into();
    serde_json::json!({ "playlist": out })
}

impl Respond for Fake {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut store = self.0.lock().unwrap();
        let quirks = store.quirks;
        let post = request.method.as_str() == "POST";
        let path = request.url.path().trim_start_matches("/rest/");
        let endpoint = path.trim_end_matches(".view").to_owned();
        let pairs: Vec<(String, String)> = if post {
            if !quirks.takes_forms {
                return ResponseTemplate::new(405);
            }
            // Nothing may stay in the address: see `Http::post`.
            assert_eq!(request.url.query(), None);
            url::form_urlencoded::parse(&request.body)
                .into_owned()
                .collect()
        } else {
            request.url.query_pairs().into_owned().collect()
        };
        let all = |key: &str| -> Vec<String> {
            let found = pairs.iter().filter(|(k, _)| k == key);
            found.map(|(_, v)| v.clone()).collect()
        };
        let one = |key: &str| all(key).into_iter().next();
        let number = |key: &str| one(key).and_then(|v| v.parse::<u32>().ok());
        let writes = ["createPlaylist", "updatePlaylist", "deletePlaylist"];
        if !writes.contains(&endpoint.as_str()) {
            if quirks.breaks_after_writing && !store.writes.is_empty() {
                return failed(0, "broken");
            }
            return match endpoint.as_str() {
                "getPlaylists" => {
                    let lists: Vec<_> = store.lists.iter().map(describe).collect();
                    json(serde_json::json!({"playlists": {"playlist": lists}}))
                }
                "getPlaylist" => {
                    let id = number("id");
                    match store.lists.iter().find(|l| Some(l.id) == id) {
                        Some(list) => json(detail(list)),
                        None => failed(70, "Playlist not found"),
                    }
                }
                _ => failed(0, "unexpected"),
            };
        }
        store.writes.push((
            request.method.to_string(),
            endpoint.clone(),
            pairs
                .iter()
                .filter(|(k, _)| !["u", "t", "s", "v", "c", "f"].contains(&k.as_str()))
                .cloned()
                .collect(),
        ));
        if quirks.refuses {
            return failed(50, "Permission denied");
        }
        if quirks.ignores_writes {
            return json(serde_json::json!({}));
        }
        let mut songs = all("songId");
        if quirks.drops_one {
            songs.pop();
        }
        let mut answer = serde_json::json!({});
        match endpoint.as_str() {
            "createPlaylist" => {
                if let Some(id) = number("playlistId") {
                    let list = store.lists.iter_mut().find(|l| l.id == id).unwrap();
                    list.songs = songs;
                    list.missing = 0;
                } else {
                    let id = store.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1;
                    let list = List {
                        id,
                        name: one("name").unwrap(),
                        owner: "ana".into(),
                        songs,
                        missing: 0,
                    };
                    if quirks.returns_created {
                        answer = detail(&list);
                    }
                    store.lists.push(list);
                }
            }
            "updatePlaylist" => {
                let id = number("playlistId").unwrap();
                let list = store.lists.iter_mut().find(|l| l.id == id).unwrap();
                if let Some(name) = one("name") {
                    list.name = name;
                }
                if !quirks.ignores_edits {
                    if let Some(index) = number("songIndexToRemove") {
                        list.songs.remove(index as usize);
                    }
                    list.songs.extend(all("songIdToAdd"));
                }
            }
            _ => {
                let id = number("id");
                store.lists.retain(|l| Some(l.id) != id);
            }
        }
        if quirks.fails_after_writing {
            return failed(0, "late failure");
        }
        json(answer)
    }
}

impl Fake {
    fn set(&self, quirks: Quirks) {
        self.0.lock().unwrap().quirks = quirks;
    }

    fn list(&self, songs: &[&str]) {
        let mut store = self.0.lock().unwrap();
        let id = store.lists.len() as u32 + 1;
        store.lists.push(List {
            id,
            name: format!("Mix {id}"),
            owner: "Ana".into(),
            songs: songs.iter().map(|s| (*s).to_owned()).collect(),
            missing: 0,
        });
    }

    fn change(&self, f: impl FnOnce(&mut List)) {
        f(&mut self.0.lock().unwrap().lists[0]);
    }

    fn songs(&self) -> Vec<String> {
        self.0.lock().unwrap().lists[0].songs.clone()
    }

    fn count(&self) -> usize {
        self.0.lock().unwrap().lists.len()
    }

    /// The writes as `METHOD endpoint`.
    fn writes(&self) -> Vec<String> {
        let store = self.0.lock().unwrap();
        let writes = store.writes.iter();
        writes.map(|(m, e, _)| format!("{m} {e}")).collect()
    }

    fn params(&self, write: usize) -> Vec<(String, String)> {
        self.0.lock().unwrap().writes[write].2.clone()
    }
}

struct Setup {
    fake: Fake,
    source: SubsonicSource,
    _server: MockServer,
}

async fn setup(songs: &[&str]) -> Setup {
    let server = MockServer::start().await;
    let fake = Fake::default();
    fake.list(songs);
    Mock::given(any())
        .respond_with(fake.clone())
        .mount(&server)
        .await;
    Setup {
        source: source(&server),
        fake,
        _server: server,
    }
}

fn ids(songs: &[&str]) -> Vec<SongId> {
    songs.iter().map(|s| SongId((*s).into())).collect()
}

async fn edit(setup: &Setup, edit: PlaylistEdit) -> PlaylistReport {
    let job = PlaylistJob::Edit {
        id: PlaylistId("1".into()),
        name: "Mix 1".into(),
        edit,
    };
    setup.source.write_playlist(job).await.unwrap()
}

fn held(report: &PlaylistReport) -> Vec<String> {
    match &report.now {
        PlaylistNow::Holds { songs, .. } => songs.iter().map(|s| s.id.0.clone()).collect(),
        other => panic!("{other:?}"),
    }
}

fn remove(seen: &[&str], index: usize) -> PlaylistEdit {
    PlaylistEdit::Remove {
        seen: ids(seen),
        index,
    }
}

fn shift(seen: &[&str], from: usize, to: usize) -> PlaylistEdit {
    PlaylistEdit::Move {
        seen: ids(seen),
        from,
        to,
    }
}

fn add(songs: &[&str]) -> PlaylistEdit {
    PlaylistEdit::Add(ids(songs))
}

macro_rules! assert_result {
    ($report:expr, $pattern:pat) => {
        match $report.result {
            $pattern => {}
            ref other => panic!("{other:?}"),
        }
    };
}

#[tokio::test]
async fn a_server_that_edits_gets_only_the_change() {
    let setup = setup(&["a", "b"]).await;
    let report = edit(&setup, add(&["c"])).await;
    assert_result!(report, PlaylistResult::Done);
    assert_eq!(held(&report), ["a", "b", "c"]);
    let report = edit(&setup, remove(&["a", "b", "c"], 1)).await;
    assert_result!(report, PlaylistResult::Done);
    assert_eq!(setup.fake.songs(), ["a", "c"]);
    assert_eq!(
        setup.fake.writes(),
        ["GET updatePlaylist", "GET updatePlaylist"]
    );
}

#[tokio::test]
async fn a_server_that_ignores_the_edit_gets_the_whole_list() {
    let setup = setup(&["a", "b", "a"]).await;
    setup.fake.set(Quirks {
        ignores_edits: true,
        ..Quirks::default()
    });
    let report = edit(&setup, add(&["c"])).await;
    assert_result!(report, PlaylistResult::Done);
    assert_eq!(setup.fake.songs(), ["a", "b", "a", "c"]);
    // The third one, not the first copy of the same song.
    let report = edit(&setup, remove(&["a", "b", "a", "c"], 2)).await;
    assert_result!(report, PlaylistResult::Done);
    assert_eq!(setup.fake.songs(), ["a", "b", "c"]);
    assert_eq!(
        setup.fake.writes()[2..],
        ["GET updatePlaylist", "GET createPlaylist"]
    );
}

#[tokio::test]
async fn moving_rewrites_the_list_and_the_last_song_can_be_removed() {
    let setup = setup(&["a", "b", "c"]).await;
    let report = edit(&setup, shift(&["a", "b", "c"], 2, 1)).await;
    assert_result!(report, PlaylistResult::Done);
    assert_eq!(setup.fake.songs(), ["a", "c", "b"]);
    assert_eq!(setup.fake.writes(), ["GET createPlaylist"]);

    setup.fake.change(|l| l.songs = vec!["a".into()]);
    setup.fake.set(Quirks {
        ignores_edits: true,
        ..Quirks::default()
    });
    let report = edit(&setup, remove(&["a"], 0)).await;
    assert_result!(report, PlaylistResult::Done);
    assert!(setup.fake.songs().is_empty());
}

#[tokio::test]
async fn two_copies_swapped_need_no_write() {
    let setup = setup(&["a", "a"]).await;
    let report = edit(&setup, shift(&["a", "a"], 0, 1)).await;
    assert_result!(report, PlaylistResult::Done);
    assert!(setup.fake.writes().is_empty());
}

#[tokio::test]
async fn a_list_that_changed_is_left_alone() {
    let setup = setup(&["a", "b"]).await;
    let stale = [
        remove(&["a", "b", "c"], 0),
        remove(&["b", "a"], 0),
        remove(&["a", "x"], 0),
        remove(&["a", "b"], 2),
        shift(&["b", "a"], 0, 1),
        shift(&["a", "b"], 0, 2),
        PlaylistEdit::Rename {
            seen: "Old".into(),
            name: "New".into(),
        },
        PlaylistEdit::Delete {
            seen_name: "Mix 1".into(),
            seen_count: Some(3),
            seen: None,
        },
        // As many songs, but others.
        PlaylistEdit::Delete {
            seen_name: "Mix 1".into(),
            seen_count: None,
            seen: Some(["x", "b"].map(|id| SongId(id.into())).into()),
        },
        PlaylistEdit::Delete {
            seen_name: "Old".into(),
            seen_count: None,
            seen: None,
        },
    ];
    for change in stale {
        let report = edit(&setup, change.clone()).await;
        assert!(
            matches!(report.result, PlaylistResult::Changed),
            "{change:?}"
        );
        assert_eq!(held(&report), ["a", "b"]);
    }
    assert!(setup.fake.writes().is_empty());
}

#[tokio::test]
async fn hidden_entries_and_foreign_lists_are_not_touched() {
    let setup = setup(&["a", "b"]).await;
    setup.fake.change(|l| l.missing = 1);
    for change in [
        add(&["c"]),
        remove(&["a", "b"], 0),
        shift(&["a", "b"], 0, 1),
    ] {
        assert_result!(edit(&setup, change).await, PlaylistResult::HiddenSongs);
    }
    assert!(setup.fake.writes().is_empty());
    // Renaming does not touch the songs.
    let report = edit(
        &setup,
        PlaylistEdit::Rename {
            seen: "Mix 1".into(),
            name: "Road & trip".into(),
        },
    )
    .await;
    assert_result!(report, PlaylistResult::Done);

    setup.fake.change(|l| {
        l.missing = 0;
        l.owner = "bob".into();
    });
    assert_result!(edit(&setup, add(&["c"])).await, PlaylistResult::ReadOnly);
    assert_eq!(setup.fake.writes(), ["GET updatePlaylist"]);
    assert!(setup.source.playlists().await.unwrap()[0].read_only);
}

#[tokio::test]
async fn success_is_only_told_after_reading_it_back() {
    let setup = setup(&["a", "b", "c"]).await;
    setup.fake.set(Quirks {
        ignores_writes: true,
        ..Quirks::default()
    });
    for change in [
        add(&["d"]),
        remove(&["a", "b", "c"], 0),
        shift(&["a", "b", "c"], 0, 1),
    ] {
        let report = edit(&setup, change).await;
        assert_result!(report, PlaylistResult::NotApplied(None));
    }
    let rename = PlaylistEdit::Rename {
        seen: "Mix 1".into(),
        name: "New".into(),
    };
    assert_result!(
        edit(&setup, rename.clone()).await,
        PlaylistResult::NotApplied(None)
    );
    let delete = PlaylistEdit::Delete {
        seen_name: "Mix 1".into(),
        seen_count: Some(3),
        seen: None,
    };
    assert_result!(
        edit(&setup, delete.clone()).await,
        PlaylistResult::NotApplied(None)
    );
    assert_eq!(setup.fake.songs(), ["a", "b", "c"]);

    setup.fake.set(Quirks {
        refuses: true,
        ..Quirks::default()
    });
    for change in [add(&["d"]), rename.clone(), delete.clone()] {
        assert_result!(
            edit(&setup, change).await,
            PlaylistResult::NotApplied(Some(SourceError::Forbidden))
        );
    }

    setup.fake.set(Quirks {
        drops_one: true,
        ..Quirks::default()
    });
    let report = edit(&setup, shift(&["a", "b", "c"], 0, 1)).await;
    assert_result!(report, PlaylistResult::Mismatch);
    assert_eq!(held(&report), ["b", "a"]);
}

#[tokio::test]
async fn what_cannot_be_read_back_is_not_confirmed() {
    for change in [
        add(&["c"]),
        PlaylistEdit::Rename {
            seen: "Mix 1".into(),
            name: "New".into(),
        },
        PlaylistEdit::Delete {
            seen_name: "Mix 1".into(),
            seen_count: None,
            seen: None,
        },
    ] {
        let setup = setup(&["a"]).await;
        setup.fake.set(Quirks {
            breaks_after_writing: true,
            ..Quirks::default()
        });
        let report = edit(&setup, change).await;
        assert_result!(report, PlaylistResult::Unconfirmed(_));
        assert!(matches!(report.now, PlaylistNow::Unknown));
    }
}

#[tokio::test]
async fn an_error_after_writing_is_judged_by_what_is_there() {
    let setup = setup(&["a"]).await;
    setup.fake.set(Quirks {
        fails_after_writing: true,
        ..Quirks::default()
    });
    assert_result!(edit(&setup, add(&["b"])).await, PlaylistResult::Done);
    // And a failed edit is never followed by a rewrite.
    setup.fake.set(Quirks {
        ignores_edits: true,
        fails_after_writing: true,
        ..Quirks::default()
    });
    let report = edit(&setup, add(&["c"])).await;
    assert_result!(report, PlaylistResult::NotApplied(Some(_)));
    assert_eq!(
        setup.fake.writes(),
        ["GET updatePlaylist", "GET updatePlaylist"]
    );
}

#[tokio::test]
async fn a_write_with_no_answer_is_not_said_to_have_failed() {
    let server = MockServer::start().await;
    let fake = Fake::default();
    fake.list(&["a"]);
    // The connection drops on the write.
    Mock::given(wiremock::matchers::path("/rest/updatePlaylist"))
        .respond_with_err(|_: &Request| std::io::Error::other("cut"))
        .mount(&server)
        .await;
    Mock::given(any())
        .respond_with(fake.clone())
        .mount(&server)
        .await;
    let setup = Setup {
        source: source(&server),
        fake,
        _server: server,
    };
    let report = edit(&setup, add(&["b"])).await;
    assert_result!(report, PlaylistResult::Unconfirmed(SourceError::Network(_)));
    assert_eq!(held(&report), ["a"]);
    assert!(setup.fake.writes().is_empty(), "no rewrite after it");
}

#[tokio::test]
async fn nothing_is_sent_to_a_list_that_cannot_be_read() {
    let setup = setup(&["a"]).await;
    let job = PlaylistJob::Edit {
        id: PlaylistId("9".into()),
        name: "Gone".into(),
        edit: add(&["b"]),
    };
    let failed = setup.source.write_playlist(job).await;
    assert!(matches!(failed, Err(SourceError::NotFound)), "{failed:?}");
    assert!(setup.fake.writes().is_empty());
}

#[tokio::test]
async fn deleting_is_checked_in_the_list_of_lists() {
    let setup = setup(&["a"]).await;
    let report = edit(
        &setup,
        PlaylistEdit::Delete {
            seen_name: "Mix 1".into(),
            seen_count: Some(1),
            seen: None,
        },
    )
    .await;
    assert_result!(report, PlaylistResult::Done);
    assert!(matches!(report.now, PlaylistNow::Gone));
    assert_eq!(setup.fake.count(), 0);
}

/// Ids long enough to fill an address with a few of them.
fn long_songs(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("{i:0>300}")).collect()
}

#[tokio::test]
async fn a_long_list_goes_as_a_form_when_the_server_reads_them() {
    let setup = setup(&[]).await;
    let songs = long_songs(40);
    setup.fake.change(|l| l.songs.clone_from(&songs));
    setup.fake.set(Quirks {
        takes_forms: true,
        ..Quirks::default()
    });
    let seen: Vec<&str> = songs.iter().map(String::as_str).collect();
    let report = edit(&setup, shift(&seen, 0, 1)).await;
    assert_result!(report, PlaylistResult::Done);
    assert_eq!(setup.fake.writes(), ["POST createPlaylist"]);
    assert_eq!(setup.fake.params(0).len(), 41);
    assert_eq!(setup.fake.songs()[1], songs[0]);
}

#[tokio::test]
async fn a_long_list_is_left_whole_when_it_cannot_be_sent() {
    let setup = setup(&[]).await;
    let songs = long_songs(40);
    setup.fake.change(|l| l.songs.clone_from(&songs));
    setup.fake.set(Quirks {
        ignores_edits: true,
        ..Quirks::default()
    });
    let seen: Vec<&str> = songs.iter().map(String::as_str).collect();
    // The move goes straight to a rewrite; the removal after being ignored.
    for change in [shift(&seen, 0, 1), remove(&seen, 0)] {
        assert_result!(edit(&setup, change).await, PlaylistResult::TooLong);
    }
    assert_eq!(setup.fake.songs(), songs);
    assert_eq!(setup.fake.writes(), ["GET updatePlaylist"]);
    // Neither is a new list cut into pieces.
    let job = PlaylistJob::Create {
        name: "Big".into(),
        songs: ids(&seen),
    };
    let report = setup.source.write_playlist(job).await.unwrap();
    assert_result!(report, PlaylistResult::TooLong);
    assert_eq!(setup.fake.count(), 1);
}

async fn create(setup: &Setup, songs: &[&str]) -> PlaylistReport {
    let job = PlaylistJob::Create {
        name: "Mix 1".into(),
        songs: ids(songs),
    };
    setup.source.write_playlist(job).await.unwrap()
}

#[tokio::test]
async fn a_new_list_is_found_whether_or_not_the_server_says_which() {
    for returns_created in [false, true] {
        let setup = setup(&["x"]).await;
        setup.fake.set(Quirks {
            returns_created,
            ..Quirks::default()
        });
        // Another list already has that name.
        let report = create(&setup, &["a", "a", "b"]).await;
        assert_result!(report, PlaylistResult::Done);
        assert_eq!(held(&report), ["a", "a", "b"]);
        let PlaylistNow::Holds { playlist, .. } = report.now else {
            panic!("no list")
        };
        assert_eq!(playlist.id.as_str(), "2");
        assert_eq!(setup.fake.songs(), ["x"]);
    }
}

#[tokio::test]
async fn a_new_list_that_is_not_there_is_not_announced() {
    let empty = setup(&[]).await;
    for (quirks, check) in [
        (
            Quirks {
                ignores_writes: true,
                ..Quirks::default()
            },
            "not applied",
        ),
        (
            Quirks {
                drops_one: true,
                ..Quirks::default()
            },
            "mismatch",
        ),
        (
            Quirks {
                breaks_after_writing: true,
                ..Quirks::default()
            },
            "unconfirmed",
        ),
    ] {
        empty.fake.set(quirks);
        empty.fake.0.lock().unwrap().writes.clear();
        let result = create(&empty, &["a", "b"]).await.result;
        let found = match result {
            PlaylistResult::NotApplied(_) => "not applied",
            PlaylistResult::Mismatch => "mismatch",
            PlaylistResult::Unconfirmed(_) => "unconfirmed",
            _ => "other",
        };
        assert_eq!(found, check);
    }
}

#[tokio::test]
async fn servers_that_say_a_list_is_read_only_are_believed() {
    let server = MockServer::start().await;
    on(
        &server,
        "getPlaylists",
        xml(
            "<playlists><playlist id=\"1\" name=\"Smart\" owner=\"ana\" readonly=\"true\"/>\
             <playlist id=\"2\" name=\"Mine\" owner=\"ANA\"/>\
             <playlist id=\"3\" name=\"Anon\"/></playlists>",
        ),
    )
    .await;
    let lists = source(&server).playlists().await.unwrap();
    let read_only: Vec<bool> = lists.iter().map(|p| p.read_only).collect();
    assert_eq!(read_only, [true, false, false]);
}
