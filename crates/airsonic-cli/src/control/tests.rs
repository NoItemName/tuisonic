use std::os::unix::fs::MetadataExt;

use acli_app::{Msg, update};
use acli_domain::{Song, SongId};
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

fn call(state: &State, tool: &str, arguments: Value) -> (Reply, Vec<Action>) {
    let call = Call::parse(tool, &arguments).unwrap();
    let mut actions = Vec::new();
    (answer(state, call, &mut actions), actions)
}

fn apply(state: &mut State, actions: Vec<Action>) {
    for action in actions {
        update(state, Msg::Action(action));
    }
}

#[test]
fn only_known_tools_with_right_arguments_are_calls() {
    let bad = [
        ("rm", json!({})),
        ("next", json!([1])),
        ("search", json!({})),
        ("search", json!({"query": 3})),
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
fn playback_needs_something_queued() {
    for tool in ["play_pause", "next", "previous"] {
        let (reply, actions) = call(&state(), tool, json!({}));
        assert_eq!(reply, Reply::error("no hay nada en la cola"));
        assert!(actions.is_empty());
    }
    let cases = [
        ("play_pause", Action::PlayPause),
        ("next", Action::Next),
        ("previous", Action::Previous),
    ];
    for (tool, action) in cases {
        let (reply, actions) = call(&queued(), tool, json!({}));
        assert_eq!((reply, actions), (Reply::ok("Listo"), vec![action]));
    }
}

#[test]
fn now_playing_tells_the_song_and_nothing_else() {
    let (reply, _) = call(&state(), "now_playing", json!({}));
    let told: Value = serde_json::from_str(&reply.text).unwrap();
    assert_eq!(told, json!({"state": "stopped", "volume_percent": 50}));

    let mut state = queued();
    state.status.position = Duration::from_secs(7);
    for (playing, name) in [
        (PlayState::Playing, "playing"),
        (PlayState::Paused, "paused"),
        (PlayState::Stopped, "stopped"),
    ] {
        state.status.state = playing;
        let (reply, actions) = call(&state, "now_playing", json!({}));
        let told: Value = serde_json::from_str(&reply.text).unwrap();
        assert_eq!(
            told,
            json!({
                "state": name, "title": "Tema 1", "artist": "Banda", "album": "Disco",
                "position_seconds": 7, "duration_seconds": 200, "volume_percent": 50,
            })
        );
        assert!(actions.is_empty());
    }
}

#[test]
fn a_search_is_typed_and_run() {
    for ambient in [false, true] {
        let mut state = state();
        state.ambient = ambient;
        state.settings_panel = Some(0);
        let (reply, actions) = call(&state, "search", json!({"query": " Spine\tta "}));
        assert!(!reply.failed);
        apply(&mut state, actions);
        assert_eq!(state.query, "Spineta");
        assert!(!state.typing && !state.ambient && state.settings_panel.is_none());
        let page = state.page().unwrap();
        assert_eq!(page.request, acli_app::Request::Search("Spineta".into()));
    }
    let (reply, actions) = call(&state(), "search", json!({"query": " a "}));
    assert!(reply.failed && actions.is_empty());
    let (_, actions) = call(&state(), "search", json!({"query": "x".repeat(500)}));
    let typed = actions
        .iter()
        .filter(|a| matches!(a, Action::SearchChar(_)));
    assert_eq!(typed.count(), MAX_QUERY);
}

#[test]
fn volume_theme_and_scene() {
    let mut state = state();
    let (_, actions) = call(&state, "set_volume", json!({"percent": 30}));
    apply(&mut state, actions);
    assert!((state.status.volume - 0.3).abs() < 0.001);

    let (_, actions) = call(&state, "set_theme", json!({"name": "latte"}));
    apply(&mut state, actions);
    assert_eq!(state.theme_name(), "latte");
    let (reply, actions) = call(&state, "set_theme", json!({"name": "rosa"}));
    assert!(reply.failed && actions.is_empty());
    assert!(reply.text.contains("mocha, latte"), "{}", reply.text);

    let (reply, actions) = call(&state, "set_scene", json!({"name": "mar"}));
    assert_eq!((reply.failed, actions), (false, vec![Action::SetScene(1)]));
    let (reply, _) = call(&state, "set_scene", json!({"name": "luna"}));
    assert!(reply.failed && reply.text.contains("bosque, mar"));
    state.lang = Lang::En;
    let (reply, _) = call(&state, "set_scene", json!({"name": "luna"}));
    assert!(reply.text.starts_with("there is no scene"));
    let (reply, _) = call(&state, "set_theme", json!({"name": "rosa"}));
    assert!(reply.text.starts_with("there is no theme"));
    state.hide_stage = true;
    let (reply, actions) = call(&state, "set_scene", json!({"name": "mar"}));
    assert!(reply.failed && actions.is_empty());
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
    for action in control.actions() {
        update(state, Msg::Action(action));
    }
}

#[test]
fn a_call_goes_through_the_socket_and_the_socket_goes_away() {
    let dir = TempDir::new().unwrap();
    let places = places(None, Some(dir.path().join("estado")));
    let not_open = Reply::error("airsonic-cli no está abierto");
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
    assert_eq!(client.join().unwrap(), Reply::ok("Listo"));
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
    assert_eq!(reply, Reply::error("airsonic-cli did not answer"));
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
