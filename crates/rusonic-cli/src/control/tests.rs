use std::os::unix::fs::MetadataExt;

use rusonic_cli_app::{Items, Msg, Repeat, Request as Fetch, Section, update};
use rusonic_cli_domain::{
    Album, AlbumId, Artist, ArtistId, PlayerEvent, PlayerStatus, Reason, SearchResults, Song,
    SongId,
};
use tempfile::TempDir;

use super::*;

fn song(n: u32) -> Song {
    Song {
        id: SongId(format!("s{n}")),
        title: format!("Tema {n}"),
        artist: Some("Banda".into()),
        album: Some("Disco".into()),
        album_id: None,
        cover: None,
        track: None,
        disc: None,
        year: None,
        duration: Some(Duration::from_secs(200)),
        suffix: None,
        bit_rate: None,
        replay_gain: Default::default(),
        artist_id: None,
        mark: Default::default(),
    }
}

#[test]
fn a_restored_queue_is_told_as_paused_and_play_pause_starts_it() {
    let mut start = state();
    start.restore_queue(&rusonic_cli_app::Snapshot {
        songs: vec![song(1), song(2)].into(),
        order: [0, 1].into(),
        current: Some(1),
        position: Duration::from_secs(30),
    });
    let mut desk = Desk::new(start);
    let now = told(&desk.ask("now_playing", json!({})));
    assert_eq!(
        (&now["state"], &now["position_seconds"]),
        (&json!("paused"), &json!(30))
    );

    let reply = desk.ask("play_pause", json!({}));
    let actions = desk.apply();
    assert_eq!(actions, [Action::PlayPause]);
    assert!(waiting(&reply));
    desk.hear(PlayState::Playing, 30);
    assert_eq!(told(&reply)["state"], json!("playing"));
}

fn found() -> SearchResults {
    SearchResults {
        artists: vec![Artist {
            id: ArtistId("7".into()),
            name: "Banda".into(),
            album_count: None,
            mark: Default::default(),
        }],
        albums: vec![Album {
            id: AlbumId("9".into()),
            name: "Disco".into(),
            artist: Some("Banda".into()),
            artist_id: None,
            cover: None,
            song_count: None,
            duration: None,
            year: None,
            genre: None,
            mark: Default::default(),
        }],
        songs: vec![song(5), song(6), song(7)],
    }
}

fn state() -> State {
    let mut state = State::default();
    state.themes = vec!["mocha".into(), "latte".into()];
    state.scenes = vec!["bosque".into(), "mar".into()];
    state.status.volume = 0.5;
    state
}

fn queued() -> State {
    let mut state = state();
    state.queue.replace(vec![song(1), song(2)], 0);
    state
}

/// The interface side without a socket, with its clock and player in hand.
struct Desk {
    control: Control,
    requests: Sender<Request>,
    state: State,
    now: Instant,
}

impl Desk {
    fn new(state: State) -> Self {
        let (requests, received) = mpsc::channel();
        let control = Control {
            requests: received,
            pending: Vec::new(),
            queued: Vec::new(),
            path: PathBuf::new(),
        };
        Self {
            control,
            requests,
            state,
            now: Instant::now(),
        }
    }

    /// Two songs queued, the first one playing.
    fn playing() -> Self {
        let mut desk = Self::new(queued());
        desk.hear(PlayState::Playing, 0);
        desk
    }

    fn ask(&mut self, tool: &str, arguments: Value) -> Receiver<Reply> {
        let call = Call::parse(tool, &arguments).unwrap();
        let (reply, answered) = mpsc::channel();
        self.requests.send(Request { call, reply }).unwrap();
        self.publish();
        answered
    }

    fn publish(&mut self) {
        self.control.advance(&self.state, self.now);
    }

    fn apply(&mut self) -> Vec<Action> {
        let actions = self.control.actions();
        for action in &actions {
            update(&mut self.state, Msg::Action(*action));
        }
        actions
    }

    /// One turn of the interface loop, the player saying what it said before.
    fn turn(&mut self) -> Vec<Action> {
        let mut status = self.state.status;
        let actions = self.apply();
        // The volume is the one thing the player takes at once.
        status.volume = self.state.status.volume;
        update(&mut self.state, Msg::Status(status));
        self.publish();
        actions
    }

    /// The player reports the current entry of the queue.
    fn hear(&mut self, playing: PlayState, seconds: u64) {
        let token = self.state.queue.current_entry().map(|e| e.token);
        let status = PlayerStatus {
            state: playing,
            token,
            position: Duration::from_secs(seconds),
            ..self.state.status
        };
        update(&mut self.state, Msg::Status(status));
        self.publish();
    }

    fn pass(&mut self, time: Duration) {
        self.now += time;
        self.publish();
    }

    fn load(&mut self, result: Result<Items, String>) {
        let generation = self
            .state
            .album_play
            .as_ref()
            .filter(|a| matches!(a.1, Load::Loading))
            .map(|a| a.0)
            .or_else(|| self.state.remote_search.as_ref().map(|s| s.generation))
            .unwrap();
        update(&mut self.state, Msg::Loaded(generation, result));
        self.publish();
    }

    /// A search already answered, so that there is something to play.
    fn searched() -> Self {
        let mut desk = Self::playing();
        let reply = desk.ask("search", json!({"query": "banda"}));
        desk.turn();
        desk.load(Ok(Items::Search(found())));
        assert!(!reply.try_recv().unwrap().failed);
        desk
    }
}

/// The answer, which has to be there and have gone well, as JSON.
fn told(reply: &Receiver<Reply>) -> Value {
    let reply = reply.try_recv().unwrap();
    assert!(!reply.failed, "{}", reply.text);
    serde_json::from_str(&reply.text).unwrap()
}

fn refused(reply: &Receiver<Reply>, text: Text) {
    assert_eq!(reply.try_recv().unwrap(), Reply::error(text.get(Lang::Es)));
}

fn waiting(reply: &Receiver<Reply>) -> bool {
    reply.try_recv() == Err(mpsc::TryRecvError::Empty)
}

#[test]
fn only_known_tools_with_right_arguments_are_calls() {
    let bad = [
        ("rm", json!({})),
        ("next", json!([1])),
        ("search", json!({})),
        ("search", json!({"query": 3})),
        ("play_result", json!({"id": 3})),
        ("set_volume", json!({"percent": 101})),
        ("set_volume", json!({"percent": -1})),
        ("set_volume", json!({"percent": 300})),
        ("set_volume", json!({"percent": "4"})),
        ("set_theme", json!(null)),
        ("set_scene", json!({"nombre": "x"})),
    ];
    for (tool, arguments) in bad {
        assert_eq!(Call::parse(tool, &arguments), None, "{tool} {arguments}");
    }
    assert_eq!(Call::parse("previous", &Value::Null), Some(Call::Previous));
}

#[test]
fn what_cannot_be_done_is_said_right_away() {
    let mut desk = Desk::new(state());
    for tool in ["play_pause", "next", "previous"] {
        refused(&desk.ask(tool, json!({})), Text::NothingQueued);
    }
    let mut desk = Desk::new(queued());
    // Stopped on the first song: there is nothing to restart nor go back to.
    refused(&desk.ask("previous", json!({})), Text::NothingAudible);
    desk.state.queue.current = Some(1);
    desk.hear(PlayState::Playing, 1);
    refused(&desk.ask("next", json!({})), Text::NoNextTrack);
    assert!(desk.turn().is_empty());
}

#[test]
fn now_playing_tells_the_song_and_nothing_else() {
    let mut desk = Desk::new(state());
    let reply = desk.ask("now_playing", json!({}));
    assert_eq!(
        told(&reply),
        json!({"state": "stopped", "volume_percent": 50})
    );

    let mut desk = Desk::new(queued());
    for (playing, name) in [
        (PlayState::Playing, "playing"),
        (PlayState::Loading, "loading"),
        (PlayState::Paused, "paused"),
        (PlayState::Stopped, "stopped"),
    ] {
        desk.hear(playing, 7);
        let reply = desk.ask("now_playing", json!({}));
        assert_eq!(
            told(&reply),
            json!({
                "state": name, "title": "Tema 1", "artist": "Banda", "album": "Disco",
                "position_seconds": 7, "duration_seconds": 200, "volume_percent": 50,
            })
        );
    }
}

#[test]
fn a_search_is_typed_run_and_answered_with_its_results() {
    for ambient in [false, true] {
        let mut desk = Desk::new(state());
        desk.state.ambient = ambient;
        desk.state.settings_panel = Some(0);
        let reply = desk.ask("search", json!({"query": " Spine\tta "}));
        desk.turn();
        assert_eq!(desk.state.query, "Spineta");
        let state = &desk.state;
        assert!(!state.typing && !state.ambient && state.settings_panel.is_none());
        let page = state.page().unwrap();
        assert_eq!(page.request, Fetch::Search("Spineta".into()));
        assert!(waiting(&reply));
        desk.load(Ok(Items::Search(found())));
        assert_eq!(
            told(&reply),
            json!({
                "query": "Spineta",
                "songs": [
                    {"id": "song:s5", "title": "Tema 5", "artist": "Banda",
                     "album": "Disco", "duration_seconds": 200},
                    {"id": "song:s6", "title": "Tema 6", "artist": "Banda",
                     "album": "Disco", "duration_seconds": 200},
                    {"id": "song:s7", "title": "Tema 7", "artist": "Banda",
                     "album": "Disco", "duration_seconds": 200},
                ],
                "albums": [{"id": "album:9", "name": "Disco", "artist": "Banda"}],
                "artists": [{"id": "artist:7", "name": "Banda"}],
            })
        );
    }
}

#[test]
fn a_query_is_cleaned_and_limited() {
    let mut desk = Desk::new(state());
    refused(
        &desk.ask("search", json!({"query": " a "})),
        Text::QueryTooShort,
    );
    desk.ask("search", json!({"query": "x".repeat(500)}));
    let typed = desk.turn();
    let typed = typed.iter().filter(|a| matches!(a, Action::SearchChar(_)));
    assert_eq!(typed.count(), MAX_QUERY);
}

#[test]
fn a_search_never_takes_the_results_of_an_earlier_one() {
    let mut desk = Desk::searched();
    let old = desk.state.remote_search.as_ref().unwrap().generation;
    let reply = desk.ask("search", json!({"query": "banda"}));
    // Not even before the actions are applied.
    desk.publish();
    assert!(waiting(&reply));
    desk.turn();
    update(
        &mut desk.state,
        Msg::Loaded(old, Ok(Items::Search(found()))),
    );
    desk.publish();
    assert!(waiting(&reply));
    // The user leaving the results does not lose them.
    update(&mut desk.state, Msg::Action(Action::Go(Section::Queue)));
    desk.load(Ok(Items::Search(found())));
    assert_eq!(told(&reply)["query"], "banda");
}

#[test]
fn a_search_that_fails_or_finds_nothing_says_so() {
    let mut desk = Desk::new(state());
    let reply = desk.ask("search", json!({"query": "nada"}));
    desk.turn();
    desk.load(Ok(Items::Search(SearchResults::default())));
    assert_eq!(reply.try_recv().unwrap(), Reply::ok("Sin resultados"));

    let reply = desk.ask("search", json!({"query": "nada"}));
    desk.turn();
    desk.load(Err("no se pudo leer /home/ana/x".into()));
    let text = "la búsqueda falló: no se pudo leer …";
    assert_eq!(reply.try_recv().unwrap(), Reply::error(text));
}

#[test]
fn a_search_is_interrupted_when_the_library_changes_under_it() {
    let mut desk = Desk::new(state());
    let reply = desk.ask("search", json!({"query": "nada"}));
    desk.turn();
    // As after showing or hiding a music folder.
    desk.state.remote_search = None;
    desk.publish();
    refused(&reply, Text::Interrupted);

    let reply = desk.ask("search", json!({"query": "nada"}));
    desk.turn();
    desk.state.remote_search.as_mut().unwrap().generation += 1;
    desk.publish();
    refused(&reply, Text::Interrupted);

    // Gone before the first look.
    let reply = desk.ask("search", json!({"query": "nada"}));
    desk.apply();
    desk.state.remote_search = None;
    desk.publish();
    refused(&reply, Text::Interrupted);
}

#[test]
fn only_so_many_results_are_told() {
    let many = SearchResults {
        artists: vec![found().artists[0].clone(); 30],
        albums: vec![found().albums[0].clone(); 30],
        songs: (0..50)
            .map(|n| Song {
                title: "x".repeat(1000),
                ..song(n)
            })
            .collect(),
    };
    let text = results(Lang::Es, "xx", &many);
    let told: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(told["songs"].as_array().unwrap().len(), SONGS_TOLD);
    assert_eq!(told["albums"].as_array().unwrap().len(), ALBUMS_TOLD);
    assert_eq!(told["artists"].as_array().unwrap().len(), ARTISTS_TOLD);
    assert_eq!(told["songs"][0]["title"].as_str().unwrap().len(), MAX_NAME);
    assert!((text.len() as u64) < MAX_LINE);
}

#[test]
fn a_found_song_is_played_with_the_others_wherever_the_user_is() {
    let mut desk = Desk::searched();
    update(&mut desk.state, Msg::Action(Action::Go(Section::Playlists)));
    update(&mut desk.state, Msg::Action(Action::Down));
    let reply = desk.ask("play_result", json!({"id": "song:s6"}));
    assert_eq!(desk.turn(), [Action::PlayFound(1)]);
    let titles: Vec<_> = desk
        .state
        .queue
        .entries
        .iter()
        .map(|e| &e.song.title)
        .collect();
    assert_eq!(titles, ["Tema 5", "Tema 6", "Tema 7"]);
    assert_eq!(desk.state.queue_cursor, 1);
    // The player still talks about the earlier song.
    assert!(waiting(&reply));
    desk.hear(PlayState::Loading, 0);
    assert!(waiting(&reply));
    desk.hear(PlayState::Playing, 0);
    let song = told(&reply);
    assert_eq!(
        (&song["state"], &song["title"]),
        (&json!("playing"), &json!("Tema 6"))
    );
}

#[test]
fn only_what_the_last_search_told_can_be_played() {
    let mut desk = Desk::playing();
    refused(
        &desk.ask("play_result", json!({"id": "song:s6"})),
        Text::NoSearch,
    );
    let mut desk = Desk::searched();
    for id in ["song:s1", "album:1", "s6", "disco:9"] {
        refused(
            &desk.ask("play_result", json!({ "id": id })),
            Text::UnknownResult,
        );
    }
    refused(
        &desk.ask("play_result", json!({"id": "artist:7"})),
        Text::ArtistNotPlayable,
    );
    assert!(desk.turn().is_empty());
}

#[test]
fn a_result_gone_before_it_is_played_is_reported() {
    for id in ["song:s6", "album:9"] {
        let mut desk = Desk::searched();
        let reply = desk.ask("play_result", json!({ "id": id }));
        desk.state.remote_search = None;
        desk.turn();
        refused(&reply, Text::Interrupted);
    }
}

#[test]
fn a_found_album_replaces_the_queue_once_its_songs_arrive() {
    let mut desk = Desk::searched();
    let reply = desk.ask("play_result", json!({"id": "album:9"}));
    assert_eq!(desk.turn(), [Action::PlayAlbum(0)]);
    assert!(waiting(&reply));
    desk.load(Ok(Items::Songs(vec![song(3), song(4)])));
    assert!(waiting(&reply));
    assert_eq!(desk.state.queue.entries.len(), 2);
    desk.hear(PlayState::Playing, 0);
    assert_eq!(told(&reply)["title"], "Tema 3");
}

#[test]
fn an_album_that_cannot_be_read_is_an_error() {
    let cases = [
        (Ok(Items::Songs(Vec::new())), "el álbum no tiene canciones"),
        (
            Ok(Items::Artists(Vec::new())),
            "el álbum no tiene canciones",
        ),
        (
            Err("se agotó el tiempo de espera".into()),
            "se agotó el tiempo de espera",
        ),
    ];
    for (result, why) in cases {
        let mut desk = Desk::searched();
        let reply = desk.ask("play_result", json!({"id": "album:9"}));
        desk.turn();
        desk.load(result);
        let text = format!("No se pudo reproducir: {why}");
        assert_eq!(reply.try_recv().unwrap(), Reply::error(text));
        assert_eq!(
            desk.state.queue.current_entry().unwrap().song.title,
            "Tema 1"
        );
    }
}

#[test]
fn play_result_waits_for_the_search_under_way() {
    let mut desk = Desk::searched();
    let search = desk.ask("search", json!({"query": "otra"}));
    let play = desk.ask("play_result", json!({"id": "song:s6"}));
    assert!(!desk.turn().contains(&Action::PlayFound(1)));
    assert!(waiting(&play));
    desk.load(Ok(Items::Search(found())));
    assert!(!search.try_recv().unwrap().failed);
    assert_eq!(desk.turn(), [Action::PlayFound(1)]);
}

#[test]
fn pausing_and_resuming_tell_how_it_ended() {
    let mut desk = Desk::playing();
    let reply = desk.ask("play_pause", json!({}));
    desk.turn();
    // The player has not heard yet.
    assert!(waiting(&reply));
    desk.hear(PlayState::Paused, 4);
    assert_eq!(told(&reply)["state"], "paused");

    let reply = desk.ask("play_pause", json!({}));
    desk.turn();
    desk.hear(PlayState::Paused, 4);
    desk.hear(PlayState::Loading, 4);
    assert!(waiting(&reply));
    desk.hear(PlayState::Playing, 4);
    assert_eq!(told(&reply)["state"], "playing");

    // From stopped it starts the current song.
    let mut desk = Desk::new(queued());
    let reply = desk.ask("play_pause", json!({}));
    desk.turn();
    assert!(waiting(&reply));
    desk.hear(PlayState::Playing, 0);
    assert_eq!(told(&reply)["title"], "Tema 1");
}

#[test]
fn next_and_previous_tell_the_song_they_got_to() {
    let mut desk = Desk::playing();
    desk.hear(PlayState::Playing, 2);
    let reply = desk.ask("next", json!({}));
    desk.turn();
    assert!(waiting(&reply));
    desk.hear(PlayState::Playing, 0);
    assert_eq!(told(&reply)["title"], "Tema 2");

    let reply = desk.ask("previous", json!({}));
    desk.turn();
    desk.hear(PlayState::Paused, 0);
    assert_eq!(told(&reply)["title"], "Tema 1");
}

#[test]
fn a_song_that_starts_over_is_waited_for() {
    // Past the first seconds, previous goes back to the start of the song.
    let mut desk = Desk::playing();
    desk.hear(PlayState::Playing, 40);
    let reply = desk.ask("previous", json!({}));
    desk.turn();
    assert!(waiting(&reply));
    desk.hear(PlayState::Playing, 0);
    let song = told(&reply);
    assert_eq!(song["title"], "Tema 1");
    assert_eq!(song["position_seconds"], 0);

    // A lone song on repeat follows itself.
    let mut desk = Desk::new(state());
    desk.state.queue.replace(vec![song_of_one()], 0);
    desk.state.queue.repeat = Repeat::All;
    desk.hear(PlayState::Playing, 100);
    let reply = desk.ask("next", json!({}));
    desk.turn();
    assert!(waiting(&reply));
    desk.hear(PlayState::Playing, 0);
    assert_eq!(told(&reply)["title"], "Tema 1");
}

fn song_of_one() -> Song {
    song(1)
}

#[test]
fn a_song_that_cannot_be_played_is_an_error() {
    let mut desk = Desk::playing();
    // An earlier failure says nothing about what is asked now.
    desk.state.play_failure.count = 3;
    let reply = desk.ask("next", json!({}));
    desk.turn();
    let token = desk.state.queue.current_entry().unwrap().token;
    let why = Reason::Other("/tmp/audio roto".into());
    update(
        &mut desk.state,
        Msg::Player(PlayerEvent::Failed(token, why)),
    );
    desk.publish();
    let text = "No se pudo reproducir: … roto";
    assert_eq!(reply.try_recv().unwrap(), Reply::error(text));
}

#[test]
fn something_else_chosen_meanwhile_is_not_confirmed() {
    let mut desk = Desk::playing();
    let reply = desk.ask("next", json!({}));
    desk.turn();
    update(&mut desk.state, Msg::Action(Action::Previous));
    desk.publish();
    refused(&reply, Text::Unconfirmed);
}

#[test]
fn volume_theme_and_scene_are_confirmed() {
    let mut desk = Desk::new(state());
    for percent in [30, 30] {
        let reply = desk.ask("set_volume", json!({ "percent": percent }));
        assert!(waiting(&reply));
        desk.turn();
        assert_eq!(told(&reply), json!({"volume_percent": 30}));
    }
    let reply = desk.ask("set_theme", json!({"name": "latte"}));
    desk.turn();
    assert_eq!(told(&reply), json!({"theme": "latte"}));
    let reply = desk.ask("set_scene", json!({"name": "mar"}));
    assert_eq!(desk.apply(), [Action::SetScene(1)]);
    // The interface tells what the stage shows once it has applied the change.
    desk.state.scene_shown = Some("mar".into());
    desk.publish();
    assert_eq!(told(&reply), json!({"scene": "mar"}));

    let reply = desk.ask("set_theme", json!({"name": "rosa"}));
    let text = reply.try_recv().unwrap().text;
    assert!(text.contains("mocha, latte"), "{text}");
    let reply = desk.ask("set_scene", json!({"name": "luna"}));
    assert!(reply.try_recv().unwrap().text.contains("bosque, mar"));
    desk.state.lang = Lang::En;
    let reply = desk.ask("set_scene", json!({"name": "luna"}));
    assert!(
        reply
            .try_recv()
            .unwrap()
            .text
            .starts_with("there is no scene")
    );
    let reply = desk.ask("set_theme", json!({"name": "rosa"}));
    assert!(
        reply
            .try_recv()
            .unwrap()
            .text
            .starts_with("there is no theme")
    );
    desk.state.lang = Lang::Es;
    desk.state.hide_stage = true;
    refused(
        &desk.ask("set_scene", json!({"name": "mar"})),
        Text::NoStage,
    );
}

#[test]
fn a_scene_is_confirmed_only_once_the_stage_shows_it() {
    let mut desk = Desk::new(state());
    let reply = desk.ask("set_scene", json!({"name": "mar"}));
    assert_eq!(desk.apply(), [Action::SetScene(1)]);
    desk.publish();
    assert!(waiting(&reply), "not changed yet");
    desk.state.scene_shown = Some("bosque".into());
    desk.publish();
    assert!(waiting(&reply), "another scene is on stage");
    desk.state.scene_shown = None;
    desk.publish();
    assert!(waiting(&reply), "a preview or nothing is not a change");
    desk.state.scene_shown = Some("mar".into());
    desk.publish();
    assert_eq!(told(&reply), json!({"scene": "mar"}));
}

#[test]
fn a_scene_already_on_stage_is_confirmed_when_asked() {
    let mut desk = Desk::new(state());
    desk.state.scene_shown = Some("mar".into());
    let reply = desk.ask("set_scene", json!({"name": "mar"}));
    desk.turn();
    assert_eq!(told(&reply), json!({"scene": "mar"}));
}

#[test]
fn a_scene_that_never_shows_is_unconfirmed() {
    let mut desk = Desk::new(state());
    let reply = desk.ask("set_scene", json!({"name": "mar"}));
    desk.turn();
    desk.pass(ACT_LIMIT - Duration::from_millis(1));
    assert!(waiting(&reply));
    desk.pass(Duration::from_millis(1));
    refused(&reply, Text::Unconfirmed);
}

#[test]
fn what_never_shows_is_not_reported_as_done() {
    let mut desk = Desk::playing();
    let reply = desk.ask("next", json!({}));
    desk.turn();
    desk.pass(ACT_LIMIT - Duration::from_millis(1));
    assert!(waiting(&reply));
    desk.pass(Duration::from_millis(1));
    refused(&reply, Text::Unconfirmed);

    // A search may take longer.
    let reply = desk.ask("search", json!({"query": "lenta"}));
    desk.turn();
    desk.pass(ACT_LIMIT);
    assert!(waiting(&reply));
    desk.pass(FETCH_LIMIT);
    refused(&reply, Text::Unconfirmed);
}

#[test]
fn calls_of_a_kind_take_turns() {
    let mut desk = Desk::new(state());
    desk.state.queue.replace(vec![song(1), song(2), song(3)], 0);
    desk.hear(PlayState::Playing, 0);
    let first = desk.ask("next", json!({}));
    let second = desk.ask("next", json!({}));
    // Other kinds do not wait for them.
    let volume = desk.ask("set_volume", json!({"percent": 10}));
    assert_eq!(desk.turn(), [Action::Next, Action::SetVolume(0.1)]);
    assert!(!volume.try_recv().unwrap().failed);
    assert!(waiting(&first) && waiting(&second));
    desk.hear(PlayState::Playing, 0);
    assert_eq!(told(&first)["title"], "Tema 2");
    assert_eq!(desk.turn(), [Action::Next]);
    desk.hear(PlayState::Playing, 0);
    assert_eq!(told(&second)["title"], "Tema 3");

    // One that never gets its turn was not done.
    let mut desk = Desk::playing();
    let first = desk.ask("play_pause", json!({}));
    desk.now += Duration::from_secs(1);
    desk.ask("play_pause", json!({}));
    let third = desk.ask("play_pause", json!({}));
    desk.control.pending[0].deadline += ACT_LIMIT;
    desk.turn();
    desk.pass(ACT_LIMIT);
    assert!(waiting(&first));
    refused(&third, Text::Busy);
}

#[test]
fn a_caller_that_left_holds_nothing_up() {
    let mut desk = Desk::playing();
    drop(desk.ask("next", json!({})));
    desk.turn();
    desk.hear(PlayState::Playing, 0);
    assert!(desk.control.pending.is_empty());
}

#[test]
fn error_messages_carry_no_paths_nor_addresses() {
    let message = r"no http://x.example/a, /home/ana y C:\musica";
    assert_eq!(redact(message), "no … … y …");
}

#[test]
fn each_side_waits_longer_than_the_one_it_waits_for() {
    for (tool, arguments) in [
        ("next", json!({})),
        ("search", json!({"query": "xx"})),
        ("play_result", json!({"id": "song:1"})),
    ] {
        let limit = Call::parse(tool, &arguments).unwrap().limit();
        assert!(patience(tool, &arguments) > limit + GRACE, "{tool}");
    }
    assert!(patience("search", &json!({"query": "xx"})) > FETCH_LIMIT);
}

#[test]
fn the_runtime_directory_comes_first_and_must_exist() {
    let dir = TempDir::new().unwrap();
    let state = Some(PathBuf::from("/estado"));
    let both = places(Some(dir.path().into()), state.clone());
    assert_eq!(both[0].path, dir.path().join(SOCKET));
    assert!(!both[0].own_dir && both[1].own_dir);
    for runtime in [None, Some("relativa".into()), Some("/no/existe".into())] {
        let only = places(runtime, state.clone());
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].path, Path::new("/estado").join(SOCKET));
    }
    assert!(places(None, None).is_empty());
    assert!(Control::open(&[]).unwrap().is_none());
}

/// Runs the interface side until the client is done.
fn pump(control: &mut Control, state: &mut State, client: &thread::JoinHandle<Reply>) {
    while !client.is_finished() {
        for action in control.actions() {
            update(state, Msg::Action(action));
        }
        control.publish(state);
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_call_goes_through_the_socket_and_the_socket_goes_away() {
    let dir = TempDir::new().unwrap();
    let places = places(None, Some(dir.path().join("estado")));
    let not_open = Reply::error("rusonic-cli no está abierto");
    assert_eq!(forward(&places, "next", &json!({}), Lang::Es), not_open);

    let mut control = Control::open(&places).unwrap().unwrap();
    let meta = fs::metadata(&places[0].path).unwrap();
    assert_eq!(meta.mode() & 0o777, 0o600);
    let parent = fs::metadata(dir.path().join("estado")).unwrap();
    assert_eq!(parent.mode() & 0o777, 0o700);
    // A second interface leaves the first one in charge.
    assert!(Control::open(&places).unwrap().is_none());

    let mut state = state();
    let to = places.clone();
    let client =
        thread::spawn(move || forward(&to, "set_volume", &json!({"percent": 80}), Lang::Es));
    pump(&mut control, &mut state, &client);
    let reply = client.join().unwrap();
    assert_eq!(reply, Reply::ok(r#"{"volume_percent":80}"#));
    assert!((state.status.volume - 0.8).abs() < 0.001);

    drop(control);
    assert!(!places[0].path.exists());
    assert_eq!(forward(&places, "next", &json!({}), Lang::Es), not_open);
}

#[test]
fn a_socket_left_behind_is_replaced() {
    let dir = TempDir::new().unwrap();
    let places = places(Some(dir.path().into()), None);
    drop(UnixListener::bind(&places[0].path).unwrap());
    assert!(places[0].path.exists());
    assert!(Control::open(&places).unwrap().is_some());
}

#[test]
fn a_line_that_is_not_a_call_closes_the_connection() {
    let dir = TempDir::new().unwrap();
    let places = places(Some(dir.path().into()), None);
    let _control = Control::open(&places).unwrap().unwrap();
    let mut stream = UnixStream::connect(&places[0].path).unwrap();
    writeln!(stream, "hola").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.is_empty());
}

#[test]
fn an_interface_that_says_nothing_is_reported() {
    let dir = TempDir::new().unwrap();
    let places = places(Some(dir.path().into()), None);
    let listener = UnixListener::bind(&places[0].path).unwrap();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
    });
    let reply = forward(&places, "next", &json!({}), Lang::En);
    assert_eq!(reply, Reply::error("rusonic-cli did not answer"));
    server.join().unwrap();
}

#[test]
fn several_remotes_act_as_one() {
    struct One(Action);
    impl Remote for One {
        fn actions(&mut self) -> Vec<Action> {
            vec![self.0]
        }
        fn publish(&mut self, _: &State) {
            self.0 = Action::Stop;
        }
    }
    let mut both = Remotes(vec![
        Box::new(One(Action::Play)),
        Box::new(One(Action::Pause)),
    ]);
    assert_eq!(both.actions(), [Action::Play, Action::Pause]);
    both.publish(&State::default());
    assert_eq!(both.actions(), [Action::Stop, Action::Stop]);
}
