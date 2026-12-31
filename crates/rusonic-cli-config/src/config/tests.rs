use std::fs;
use std::path::Path;

use super::{Config, Server, parse, write_atomic};
use crate::error::ConfigError;

fn server() -> Server {
    Server {
        url: "https://music.example.test".into(),
        username: "ana".into(),
        password_command: None,
    }
}

fn config_with(server: Server) -> Config {
    Config {
        language: None,
        browse: None,
        server: Some(server),
        playback: None,
        ..Config::default()
    }
}

fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |key| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_owned())
    }
}

fn parse_str(text: &str) -> Result<Config, ConfigError> {
    parse(text, Path::new("config.toml"))
}

#[test]
fn every_error_says_what_went_wrong_without_secrets() {
    use std::io;
    let errors = [
        ConfigError::NoConfigDir.to_string(),
        ConfigError::Io {
            path: "/x/config.toml".into(),
            source: io::Error::other("disk full"),
        }
        .to_string(),
        ConfigError::UnknownKey("theme".into()).to_string(),
        ConfigError::PasswordCommandSpawn {
            program: "pass".into(),
            source: io::Error::other("no such file"),
        }
        .to_string(),
        ConfigError::PasswordCommandOutput {
            program: "pass".into(),
        }
        .to_string(),
        ConfigError::PasswordCommandEmpty {
            program: "pass".into(),
        }
        .to_string(),
        ConfigError::Keyring(keyring::Error::NoDefaultStore).to_string(),
    ];
    assert_eq!(errors[0], "could not determine the configuration directory");
    assert_eq!(errors[1], "I/O error on /x/config.toml: disk full");
    assert_eq!(errors[2], "unknown configuration key `theme`");
    assert_eq!(
        errors[3],
        "could not run password_command `pass`: no such file"
    );
    assert_eq!(
        errors[4],
        "password_command `pass` did not print UTF-8 text"
    );
    assert_eq!(
        errors[5],
        "password_command `pass` printed an empty password"
    );
    assert!(errors[6].starts_with("keyring error:"));
}

#[test]
fn the_file_lives_in_the_app_folder_under_the_config_dir() {
    // Only computes the path; nothing is read or written.
    let path = Config::path().expect("home directory");
    assert!(path.ends_with("rusonic-cli/config.toml"), "{path:?}");
}

#[test]
fn an_unset_variable_is_not_a_value() {
    assert_eq!(super::non_empty_env("RUSONIC_CLI_TEST_NEVER_SET"), None);
}

#[test]
fn empty_values_count_as_unset() {
    use super::non_empty;
    assert_eq!(non_empty(None), None);
    assert_eq!(non_empty(Some(String::new())), None);
    assert_eq!(non_empty(Some("x".into())), Some("x".to_owned()));
    assert_eq!(non_empty(Some(" ".into())), Some(" ".to_owned()));
}

#[test]
fn parses_a_complete_server_table() {
    let text = r#"
        [server]
        url = "https://music.example.test"
        username = "ana"
        password_command = ["pass", "show", "airsonic"]
    "#;
    let config = parse_str(text).expect("valid");
    let server = config.server.expect("server table");
    assert_eq!(server.url, "https://music.example.test");
    assert_eq!(server.username, "ana");
    assert_eq!(
        server.password_command,
        Some(vec!["pass".into(), "show".into(), "airsonic".into()])
    );
}

#[test]
fn empty_file_is_an_empty_configuration() {
    assert_eq!(parse_str("").expect("valid"), Config::default());
}

#[test]
fn password_key_is_rejected_with_the_helpful_error_wherever_it_is() {
    let cases = [
        "password = \"sesame\"",
        "[server]\nurl = \"https://x.test\"\nusername = \"a\"\npassword = \"sesame\"",
        "[other]\npassword = \"sesame\"",
        "[[list]]\npassword = \"sesame\"",
        "list = [ { password = \"sesame\" } ]",
    ];
    for text in cases {
        let err = parse_str(text).expect_err(text);
        assert!(
            matches!(err, ConfigError::PasswordInConfig),
            "{text}: got {err:?}"
        );
        let message = err.to_string();
        assert!(message.contains("AIRSONIC_PASSWORD"));
        assert!(message.contains("login"));
        assert!(!message.contains("sesame"));
    }
}

#[test]
fn unknown_top_level_key_is_named() {
    let err = parse_str("theme = \"dark\"").expect_err("unknown");
    assert!(
        matches!(&err, ConfigError::UnknownKey(k) if k == "theme"),
        "{err:?}"
    );
    assert_eq!(err.to_string(), "unknown configuration key `theme`");
}

#[test]
fn the_language_is_optional_and_checked() {
    let none = parse_str("").expect("empty");
    assert_eq!(none.language(), None);
    let english = parse_str("language = \"en\"").expect("english");
    assert_eq!(english.language(), Some(rusonic_cli_domain::Lang::En));
    let err = parse_str("language = \"fr\"").expect_err("unknown language");
    assert!(
        matches!(&err, ConfigError::InvalidLanguage(code) if code == "fr"),
        "{err:?}"
    );
    let err = parse_str("language = 1").expect_err("wrong type");
    assert!(matches!(err, ConfigError::Parse { .. }), "{err:?}");
}

#[test]
fn the_browse_mode_is_optional_and_checked() {
    use rusonic_cli_domain::{Browse, Lang};
    let unsaved = crate::Preferences::default();
    let none = parse_str("").expect("empty");
    assert_eq!(none.browse, None);
    assert_eq!(none.start_browse(&unsaved), Browse::Tags);
    for (name, mode) in [("tags", Browse::Tags), ("folders", Browse::Folders)] {
        let config = parse_str(&format!("browse = \"{name}\"")).expect("known mode");
        assert_eq!(config.start_browse(&unsaved), mode);
    }
    let err = parse_str("browse = \"genres\"").expect_err("unknown mode");
    assert!(
        matches!(&err, ConfigError::InvalidBrowse(name) if name == "genres"),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        "unknown browse mode `genres`; use \"tags\" or \"folders\""
    );
    assert_eq!(
        err.message(Lang::Es),
        "modo de navegación desconocido `genres`; usá \"tags\" o \"folders\""
    );
    let err = parse_str("browse = 1").expect_err("wrong type");
    assert!(matches!(err, ConfigError::Parse { .. }), "{err:?}");
}

#[test]
fn the_last_chosen_browse_mode_wins_over_the_configured_one() {
    use rusonic_cli_domain::Browse;
    let config = parse_str("browse = \"folders\"").expect("folders");
    let saved = |name: &str| crate::Preferences {
        browse: Some(name.to_owned()),
        ..crate::Preferences::default()
    };
    assert_eq!(config.start_browse(&saved("tags")), Browse::Tags);
    // A name from a newer or damaged file is ignored.
    assert_eq!(config.start_browse(&saved("genres")), Browse::Folders);
}

#[test]
fn playback_is_optional_and_read() {
    use rusonic_cli_domain::{Format, GainMode};
    let empty = parse_str("").expect("empty");
    let none = crate::Preferences::default();
    assert_eq!(empty.transcoding(), None);
    assert_eq!(empty.start_replaygain(&none), GainMode::Off);
    let plain = parse_str("[playback]\nformat = \"original\"").expect("original");
    assert_eq!(plain.transcoding(), None);
    let text = "[playback]\nformat = \"opus\"\nmax_bitrate = 128\nreplaygain = \"album\"";
    let config = parse_str(text).expect("playback");
    assert_eq!(config.transcoding(), Some((Format::Opus, Some(128))));
    assert_eq!(config.start_replaygain(&none), GainMode::Album);
    let saved = crate::Preferences {
        replaygain: Some("off".into()),
        ..none
    };
    assert_eq!(config.start_replaygain(&saved), GainMode::Off);
}

#[test]
fn scrobbling_is_off_unless_asked_for_and_the_switch_wins() {
    let none = crate::Preferences::default();
    assert!(!parse_str("").expect("empty").start_scrobble(&none));
    let config = parse_str("[playback]\nscrobble = true").expect("playback");
    assert!(config.start_scrobble(&none));
    let saved = crate::Preferences {
        scrobble: Some(false),
        ..none
    };
    assert!(!config.start_scrobble(&saved));
    let error = parse_str("[playback]\nscrobble = \"yes\"").expect_err("type");
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
}

#[test]
fn wrong_playback_settings_say_which() {
    use rusonic_cli_domain::Lang;
    for (keys, word) in [
        ("format = \"flac\"", "flac"),
        ("replaygain = \"on\"", "`on`"),
        ("format = \"mp3\"\nmax_bitrate = 0", "`0`"),
        ("format = \"mp3\"\nmax_bitrate = -5", "`-5`"),
        ("max_bitrate = 128", "needs|necesita"),
        ("format = \"original\"\nmax_bitrate = 128", "needs|necesita"),
        ("speed = 2", "playback.speed"),
    ] {
        let error = parse_str(&format!("[playback]\n{keys}")).expect_err(keys);
        for lang in [Lang::En, Lang::Es] {
            let message = error.message(lang);
            assert!(word.split('|').any(|w| message.contains(w)), "{message}");
        }
    }
    let error = parse_str("[playback]\nmax_bitrate = \"high\"").expect_err("type");
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
    let error = parse_str("playback = 1").expect_err("type");
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
}

#[test]
fn saving_keeps_the_playback_table() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    fs::write(&path, "[playback]\nformat = \"opus\" # small\n").expect("write");
    config_with(server()).save_to(&path).expect("save");
    let text = fs::read_to_string(&path).expect("read");
    assert!(text.contains("format = \"opus\" # small"), "{text}");
}

#[test]
fn unknown_key_inside_server_is_named_with_its_table() {
    let text = "[server]\nurl = \"https://x.test\"\nusername = \"a\"\ncolor = \"red\"";
    let err = parse_str(text).expect_err("unknown");
    assert!(
        matches!(&err, ConfigError::UnknownKey(k) if k == "server.color"),
        "{err:?}"
    );
}

#[test]
fn wrong_type_for_server_is_a_parse_error_not_an_unknown_key() {
    let err = parse_str("server = \"https://x.test\"").expect_err("wrong type");
    assert!(matches!(err, ConfigError::Parse { .. }), "{err:?}");
}

#[test]
fn missing_required_server_field_is_a_parse_error() {
    let err = parse_str("[server]\nurl = \"https://x.test\"").expect_err("no username");
    assert!(matches!(err, ConfigError::Parse { .. }), "{err:?}");
}

#[test]
fn invalid_toml_is_a_parse_error_that_names_the_file() {
    let err = parse_str("[server").expect_err("broken");
    assert!(matches!(&err, ConfigError::Parse { path, .. } if path == Path::new("config.toml")));
    assert!(err.to_string().contains("config.toml"));
}

#[test]
fn load_from_a_missing_file_gives_an_empty_configuration() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = Config::load_from(&dir.path().join("config.toml")).expect("missing is fine");
    assert_eq!(config, Config::default());
}

#[test]
fn load_from_a_directory_reports_io_with_the_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = Config::load_from(dir.path()).expect_err("a directory is not a file");
    assert!(matches!(&err, ConfigError::Io { path, .. } if path == dir.path()));
}

#[test]
fn save_then_load_round_trips_every_field() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("config.toml");
    let config = config_with(Server {
        url: "https://music.example.test".into(),
        username: "ana".into(),
        password_command: Some(vec!["cat".into(), "/run/secret-file".into()]),
    });
    config.save_to(&path).expect("save creates the directory");
    assert_eq!(Config::load_from(&path).expect("load"), config);
}

#[test]
fn save_without_password_command_omits_the_key() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    config_with(server()).save_to(&path).expect("save");
    let text = fs::read_to_string(&path).expect("read");
    assert!(!text.contains("password_command"));
    assert!(!text.contains("password"));
    assert!(text.contains("username = \"ana\""));
}

#[test]
fn saving_a_login_keeps_comments_format_and_the_state() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    let text = "\
# Mi configuración
language = 'es' # en castellano

# El server de casa
[server]
url = \"https://music.example.test\" # sin barra final
username = 'ana'
password_command = [
    \"pass\", # el de siempre
]

[state]
# bajito
volume = 10
hidden_folders = [\"2\"]
";
    fs::write(&path, text).expect("seed");
    let mut config = Config::load_from(&path).expect("load");
    config.save_to(&path).expect("save");
    assert_eq!(fs::read_to_string(&path).expect("read"), text);

    let server = config.server.as_mut().expect("server");
    server.url = "https://other.test".into();
    server.password_command = None;
    config.save_to(&path).expect("save");
    let expected = text
        .replace("https://music.example.test", "https://other.test")
        .replace(
            "password_command = [\n    \"pass\", # el de siempre\n]\n",
            "",
        );
    assert_eq!(fs::read_to_string(&path).expect("read"), expected);
}

#[test]
fn a_first_login_adds_the_server_beside_the_state() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    fs::write(&path, "[state]\nvolume = 10\n").expect("seed");
    let mut with_command = server();
    with_command.password_command = Some(vec!["pw".into()]);
    let config = config_with(with_command);
    config.save_to(&path).expect("save");
    assert_eq!(Config::load_from(&path).expect("load"), config);
    let text = fs::read_to_string(&path).expect("read");
    assert!(text.starts_with("[state]\nvolume = 10\n"), "{text}");
}

#[test]
fn saving_without_a_server_removes_only_that_table() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    config_with(server()).save_to(&path).expect("save");
    let language = Config {
        language: Some("en".into()),
        browse: Some("folders".into()),
        server: None,
        playback: None,
        ..Config::default()
    };
    language.save_to(&path).expect("save");
    assert_eq!(Config::load_from(&path).expect("load"), language);
}

#[test]
fn a_comment_at_the_end_stays_above_a_new_table() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    for ending in ["\n", ""] {
        fs::write(&path, format!("# solo una nota{ending}")).expect("seed");
        config_with(server()).save_to(&path).expect("save");
        let text = fs::read_to_string(&path).expect("read");
        assert!(text.starts_with("# solo una nota\n\n[server]\n"), "{text}");
    }
}

#[test]
fn a_state_table_is_accepted_but_not_a_password_inside_it() {
    assert!(parse_str("[state]\nfuture = 1\nvolume = \"loud\"").is_ok());
    let err = parse_str("[state]\npassword = \"sesame\"").expect_err("password");
    assert!(matches!(err, ConfigError::PasswordInConfig), "{err:?}");
}

#[cfg(unix)]
#[test]
fn saved_file_is_private_even_when_it_replaces_a_public_one() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    fs::write(&path, "").expect("seed");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("chmod");
    config_with(server()).save_to(&path).expect("save");
    let mode = fs::metadata(&path).expect("stat").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn atomic_write_leaves_no_temporary_file_behind() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    write_atomic(&path, b"first").expect("first");
    write_atomic(&path, b"second").expect("second");
    assert_eq!(fs::read_to_string(&path).expect("read"), "second");
    let names: Vec<String> = fs::read_dir(dir.path())
        .expect("list")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["config.toml".to_owned()]);
}

#[test]
fn failed_atomic_write_reports_the_path_and_cleans_up() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    // A directory where the file should go makes the final rename fail.
    fs::create_dir(&path).expect("mkdir");
    let err = write_atomic(&path, b"data").expect_err("rename onto a directory");
    assert!(matches!(&err, ConfigError::Io { path: p, .. } if *p == path));
    let leftovers = fs::read_dir(dir.path()).expect("list").count();
    assert_eq!(leftovers, 1, "only the directory itself should remain");
}

#[test]
fn saving_under_a_regular_file_fails_with_io() {
    let dir = tempfile::tempdir().expect("tempdir");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, "x").expect("seed");
    let err = config_with(server())
        .save_to(&blocker.join("config.toml"))
        .expect_err("parent is a file");
    assert!(matches!(err, ConfigError::Io { .. }), "{err:?}");
}

#[test]
fn saving_a_root_path_has_no_parent_directory() {
    let err = Config::default()
        .save_to(Path::new("/"))
        .expect_err("no parent");
    assert!(matches!(err, ConfigError::NoConfigDir), "{err:?}");
}

#[test]
fn environment_overrides_url_and_user_from_the_file() {
    let config = config_with(server());
    let env = env_of(&[
        ("AIRSONIC_URL", "https://other.test"),
        ("AIRSONIC_USER", "bob"),
    ]);
    let resolved = config.resolve_server_with(env).expect("resolved");
    assert_eq!(resolved.url, "https://other.test");
    assert_eq!(resolved.username, "bob");
}

#[test]
fn empty_environment_values_are_ignored_and_the_file_wins() {
    let config = config_with(server());
    let resolved = config
        .resolve_server_with(env_of(&[("AIRSONIC_URL", ""), ("AIRSONIC_USER", "")]))
        .expect("from file");
    assert_eq!(resolved, server());
}

#[test]
fn environment_alone_can_define_a_server() {
    let resolved = Config::default()
        .resolve_server_with(env_of(&[
            ("AIRSONIC_URL", "https://env.test"),
            ("AIRSONIC_USER", "carla"),
        ]))
        .expect("from env");
    assert_eq!(resolved.url, "https://env.test");
    assert_eq!(resolved.username, "carla");
    assert_eq!(resolved.password_command, None);
}

#[test]
fn missing_url_or_user_means_no_server() {
    let none = Config::default();
    assert!(none.resolve_server_with(env_of(&[])).is_none());
    assert!(
        none.resolve_server_with(env_of(&[("AIRSONIC_URL", "https://x.test")]))
            .is_none()
    );
    assert!(
        none.resolve_server_with(env_of(&[("AIRSONIC_USER", "ana")]))
            .is_none()
    );
}

#[test]
fn empty_values_in_the_file_mean_no_server() {
    let blank_url = config_with(Server {
        url: String::new(),
        username: "ana".into(),
        password_command: None,
    });
    assert!(blank_url.resolve_server_with(env_of(&[])).is_none());
    let blank_user = config_with(Server {
        url: "https://x.test".into(),
        username: String::new(),
        password_command: None,
    });
    assert!(blank_user.resolve_server_with(env_of(&[])).is_none());
}

#[test]
fn resolved_server_keeps_the_password_command_from_the_file() {
    let mut file = server();
    file.password_command = Some(vec!["pw".into()]);
    let resolved = config_with(file)
        .resolve_server_with(env_of(&[("AIRSONIC_USER", "bob")]))
        .expect("resolved");
    assert_eq!(resolved.password_command, Some(vec!["pw".to_owned()]));
    assert_eq!(resolved.username, "bob");
}

#[test]
fn errors_are_told_in_the_chosen_language() {
    use rusonic_cli_domain::Lang;
    let error = ConfigError::Io {
        path: "/x/config.toml".into(),
        source: std::io::Error::other("disk full"),
    };
    assert_eq!(
        error.message(Lang::Es),
        "error de E/S en /x/config.toml: disk full"
    );
    assert_eq!(
        error.message(Lang::En),
        "I/O error on /x/config.toml: disk full"
    );
}

#[test]
fn keys_are_one_key_or_a_list_each() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        "[keys]\nnext = \"x\"\nquit = [\"q\", \"Ctrl+q\"]\nmotion = []\n",
    )
    .expect("seed");
    let keys = Config::load_from(&path).expect("load").keys;
    assert_eq!(keys["next"], ["x"]);
    assert_eq!(keys["quit"], ["q", "Ctrl+q"]);
    assert!(keys["motion"].is_empty());

    for wrong in ["next = 3", "next = [\"x\", 3]", "next = { key = \"x\" }"] {
        fs::write(&path, format!("[keys]\n{wrong}\n")).expect("seed");
        let error = Config::load_from(&path).expect_err(wrong);
        assert!(matches!(error, ConfigError::InvalidKeys(ref action) if action == "next"));
    }
    fs::write(&path, "keys = 3\n").expect("seed");
    let error = Config::load_from(&path).expect_err("not a table");
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
}
