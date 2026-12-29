use std::sync::Arc;
use std::time::Duration;

use crate::{
    Album, AlbumId, AlbumOrder, ArtistId, CoverId, Directory, Folder, FolderId, Lang, PlayState,
    Player, PlayerStatus, PlaylistId, Reason, SecretUrl, Song, SongId, SourceError, Track,
    Waveform,
};

const SECRET: &str = "https://music.example.test/rest/stream?u=sesame&t=abc&s=xyz";

#[test]
fn secret_url_debug_never_shows_the_url() {
    let url = SecretUrl::new(SECRET);
    let debug = format!("{url:?}");
    assert_eq!(debug, "SecretUrl([REDACTED])");
    assert!(!debug.contains("sesame"));
    assert!(!debug.contains("music.example.test"));
    assert!(!format!("{url:#?}").contains("sesame"));
}

#[test]
fn secret_url_hides_itself_inside_containers() {
    let track = Track {
        token: 7,
        url: SecretUrl::new(SECRET),
        suffix: Some("flac".into()),
        transcode: None,
        duration: None,
        replay_gain: Default::default(),
    };
    let text = format!("{track:?} {:?}", Some(&track.url));
    assert!(!text.contains("sesame"));
    assert!(!text.contains("rest/stream"));
    assert!(text.contains("REDACTED"));
    assert!(text.contains("token: 7"));
}

#[test]
fn secret_url_exposes_the_exact_value_and_compares_by_value() {
    let from_str = SecretUrl::new("https://a.test/x");
    let from_string = SecretUrl::new(String::from("https://a.test/x"));
    assert_eq!(from_str.expose(), "https://a.test/x");
    assert_eq!(from_str, from_string);
    assert_ne!(from_str, SecretUrl::new("https://a.test/y"));
}

#[test]
fn ids_show_their_raw_value() {
    let song = SongId("42-abc".into());
    assert_eq!(song.as_str(), "42-abc");
    assert_eq!(song.to_string(), "42-abc");
    assert_eq!(AlbumId("a".into()).to_string(), "a");
    assert_eq!(ArtistId("b".into()).as_str(), "b");
    assert_eq!(PlaylistId("p".into()).to_string(), "p");
    assert_eq!(CoverId("c".into()).as_str(), "c");
}

#[test]
fn ids_order_by_value() {
    let mut ids = [AlbumId("b".into()), AlbumId("a".into())];
    ids.sort();
    assert_eq!(ids[0].as_str(), "a");
    assert_eq!(ids[1].as_str(), "b");
}

#[test]
fn source_errors_read_well_and_carry_no_credentials() {
    let cases = [
        (SourceError::Auth, "wrong user name or password"),
        (SourceError::Unsupported, "not supported by this server"),
        (SourceError::NotFound, "not found"),
        (
            SourceError::Network("timeout".into()),
            "network error: timeout",
        ),
        (
            SourceError::Server {
                code: 40,
                message: "bad login".into(),
            },
            "server error 40: bad login",
        ),
        (
            SourceError::Decode("missing field".into()),
            "unexpected response: missing field",
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(error.to_string(), expected);
        assert!(!format!("{error:?}").contains("sesame"));
    }
}

#[test]
fn defaults_describe_an_idle_player() {
    let status = PlayerStatus::default();
    assert_eq!(status.state, PlayState::Stopped);
    assert_eq!(status.token, None);
    assert_eq!(status.position, Duration::ZERO);
    assert_eq!(status.duration, None);
    assert_eq!(status.volume, 0.0);
    assert_eq!(status.sample_rate, 0);
    assert_eq!(PlayState::default(), PlayState::Stopped);
    assert_eq!(Waveform::default().known, 0);
    assert!(Waveform::default().peaks.is_empty());
    assert_eq!(AlbumOrder::Newest, AlbumOrder::Newest);
}

struct Silent;

impl Player for Silent {
    fn play(&self, _: Track) {}
    fn prepare_next(&self, _: Option<Track>) {}
    fn pause(&self) {}
    fn resume(&self) {}
    fn stop(&self) {}
    fn seek(&self, _: Duration) {}
    fn set_volume(&self, _: f32) {}
    fn status(&self) -> PlayerStatus {
        PlayerStatus::default()
    }
    fn samples(&self, out: &mut [f32]) {
        out.fill(0.0);
    }
}

#[test]
fn player_without_waveform_support_reports_none() {
    assert!(Silent.waveform().is_none());
    // A player with nothing to level ignores the mode.
    Silent.set_replaygain(crate::GainMode::Track);
}

#[test]
fn player_can_report_a_waveform_through_a_trait_object() {
    struct Drawn;
    impl Player for Drawn {
        fn play(&self, _: Track) {}
        fn prepare_next(&self, _: Option<Track>) {}
        fn pause(&self) {}
        fn resume(&self) {}
        fn stop(&self) {}
        fn seek(&self, _: Duration) {}
        fn set_volume(&self, _: f32) {}
        fn status(&self) -> PlayerStatus {
            PlayerStatus::default()
        }
        fn samples(&self, _: &mut [f32]) {}
        fn waveform(&self) -> Option<Arc<Waveform>> {
            Some(Arc::new(Waveform {
                token: 3,
                peaks: vec![0.5, 0.0],
                known: 1,
            }))
        }
    }
    let player: Box<dyn Player> = Box::new(Drawn);
    let wave = player.waveform().expect("waveform");
    assert_eq!(wave.token, 3);
    assert_eq!(wave.known, 1);
    assert_eq!(wave.peaks, vec![0.5, 0.0]);
}

#[test]
fn album_values_compare_by_content() {
    let album = Album {
        id: AlbumId("a1".into()),
        name: "Name".into(),
        artist: None,
        artist_id: None,
        cover: None,
        song_count: Some(3),
        duration: None,
        year: None,
        genre: None,
        mark: Default::default(),
    };
    assert_eq!(album.clone(), album);
}

#[test]
fn source_errors_are_told_in_the_chosen_language() {
    let error = SourceError::Server {
        code: 40,
        message: "bad login".into(),
    };
    assert_eq!(error.message(Lang::Es), "error del servidor 40: bad login");
    assert_eq!(error.message(Lang::En), "server error 40: bad login");
}

fn told(reason: Reason, es: &str, en: &str) {
    assert_eq!(reason.message(Lang::Es), es);
    assert_eq!(reason.message(Lang::En), en);
    assert_eq!(reason.to_string(), en);
}

#[test]
fn server_reasons_are_told_in_the_chosen_language() {
    let error = SourceError::Network(Reason::CouldNotConnect);
    assert_eq!(error.message(Lang::Es), "error de red: no se pudo conectar");
    assert_eq!(error.to_string(), "network error: could not connect");
    told(
        Reason::InvalidAddress,
        "la dirección del servidor no es válida",
        "invalid server address",
    );
    told(Reason::InvalidJson, "JSON inválido", "invalid JSON");
    told(Reason::TruncatedXml, "XML incompleto", "truncated XML");
    told(Reason::from("as is"), "as is", "as is");
}

#[test]
fn playback_reasons_are_told_in_the_chosen_language() {
    told(
        Reason::NoOutputDevice,
        "no hay ningún dispositivo de salida",
        "no output device",
    );
    told(
        Reason::OutputLost(Box::new(Reason::DeviceKeepsFailing)),
        "se perdió la salida de audio: el dispositivo sigue fallando",
        "audio output lost: the device keeps failing",
    );
    told(
        Reason::CannotDecode(Box::new(Reason::DownloadCutShort)),
        "no se puede decodificar: error de red: la descarga quedó incompleta",
        "cannot decode: network error: the download was cut short",
    );
    told(
        Reason::StreamRefusedStatus(403),
        "el servidor rechazó la transmisión (HTTP 403)",
        "the server refused the stream (HTTP 403)",
    );
}

#[test]
fn directories_are_merged_by_name_keeping_one_of_each_id() {
    let folder = |id: &str, name: &str| Folder {
        id: FolderId(id.into()),
        name: name.into(),
        artist: None,
        cover: None,
        mark: Default::default(),
    };
    let holding = |folders: Vec<Folder>| Directory {
        folders,
        ..Default::default()
    };
    let merged = Directory::merged(
        vec![
            holding(vec![folder("1", "beta"), folder("2", "Alfa")]),
            holding(vec![
                folder("1", "beta"),
                folder("3", "alfa"),
                folder("4", "gone"),
            ]),
        ],
        &[holding(vec![folder("4", "gone")])],
    );
    let ids: Vec<_> = merged.folders.iter().map(|f| f.id.as_str()).collect();
    // Equal names keep the order the roots came in.
    assert_eq!(ids, ["2", "3", "1"]);
}

#[test]
fn joined_folders_keep_each_songs_block_in_order() {
    let folder = |id: &str, name: &str| Folder {
        id: FolderId(id.into()),
        name: name.into(),
        artist: None,
        cover: None,
        mark: Default::default(),
    };
    let song = |id: &str, title: &str| Song {
        id: SongId(id.into()),
        title: title.into(),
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
        replay_gain: Default::default(),
        artist_id: None,
        mark: Default::default(),
    };
    let holding = |folders: Vec<Folder>, songs: Vec<Song>| Directory {
        folders,
        songs,
        ..Default::default()
    };
    let joined = Directory::joined(vec![
        holding(
            vec![folder("1", "beta")],
            vec![song("s1", "Zeta"), song("s2", "Alfa")],
        ),
        holding(
            vec![folder("2", "Alfa"), folder("1", "beta")],
            vec![song("s3", "Beta"), song("s1", "Zeta")],
        ),
    ]);
    let ids: Vec<_> = joined.folders.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["2", "1"]);
    let titles: Vec<_> = joined.songs.iter().map(|s| s.title.as_str()).collect();
    // Not sorted by title: the first folder's songs come first, then the next's.
    assert_eq!(titles, ["Zeta", "Alfa", "Beta"]);
}
