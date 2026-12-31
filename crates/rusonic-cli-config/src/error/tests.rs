use std::path::PathBuf;

use rusonic_cli_domain::Lang;

use super::ConfigError;

/// One of every variant, with the parts they carry.
fn every_variant() -> Vec<ConfigError> {
    let io = || std::io::Error::other("disco lleno");
    let toml_error = "a = ".parse::<toml::Table>().unwrap_err();
    let edit_error = "a =".parse::<toml_edit::DocumentMut>().unwrap_err();
    vec![
        ConfigError::NoConfigDir,
        ConfigError::Io {
            path: PathBuf::from("/x/config.toml"),
            source: io(),
        },
        ConfigError::Parse {
            path: PathBuf::from("/x/config.toml"),
            source: toml_error,
        },
        ConfigError::Syntax {
            path: PathBuf::from("/x/config.toml"),
            source: Box::new(edit_error),
        },
        ConfigError::Retire {
            path: PathBuf::from("/x/preferences.toml"),
            source: io(),
        },
        ConfigError::UnknownKey("foo".into()),
        ConfigError::InvalidLanguage("fr".into()),
        ConfigError::InvalidBrowse("mosaico".into()),
        ConfigError::InvalidKeys("next".into()),
        ConfigError::PasswordInConfig,
        ConfigError::PasswordCommandSpawn {
            program: "pass".into(),
            source: io(),
        },
        ConfigError::PasswordCommandFailed {
            program: "pass".into(),
            status: "exit status: 1".into(),
        },
        ConfigError::PasswordCommandOutput {
            program: "pass".into(),
        },
        ConfigError::PasswordCommandEmpty {
            program: "pass".into(),
        },
        ConfigError::Keyring(keyring::Error::NoDefaultStore),
    ]
}

#[test]
fn every_message_is_shown_in_both_languages() {
    for error in every_variant() {
        let english = error.message(Lang::En);
        let spanish = error.message(Lang::Es);
        assert_eq!(english, error.to_string());
        assert!(!spanish.is_empty(), "{error:?}");
        assert_ne!(spanish, english, "{error:?} is not translated");
    }
}

#[test]
fn messages_name_the_file_and_the_problem() {
    let io = ConfigError::Io {
        path: PathBuf::from("/x/config.toml"),
        source: std::io::Error::other("disco lleno"),
    };
    assert_eq!(
        io.message(Lang::Es),
        "error de E/S en /x/config.toml: disco lleno"
    );
    assert_eq!(
        ConfigError::UnknownKey("foo".into()).message(Lang::Es),
        "clave de configuración desconocida `foo`"
    );
    assert!(
        ConfigError::InvalidLanguage("fr".into())
            .message(Lang::Es)
            .contains("\"es\" o \"en\"")
    );
    assert!(
        ConfigError::PasswordCommandFailed {
            program: "pass".into(),
            status: "exit status: 1".into(),
        }
        .message(Lang::Es)
        .contains("falló (exit status: 1)")
    );
}
