use std::collections::HashMap;
use std::sync::Mutex;

use secrecy::{ExposeSecret, SecretString};

use super::{
    KEYRING_SERVICE, LEGACY_KEYRING_SERVICE, Vault, find_password_with, forget_with,
    run_password_command, store_with,
};
use crate::config::Server;
use crate::error::ConfigError;

/// In-memory keyring. `broken` makes every call fail as if no keyring existed.
#[derive(Default)]
struct MemoryVault {
    items: Mutex<HashMap<String, String>>,
    broken: bool,
}

fn key(service: &str, account: &str) -> String {
    format!("{service}/{account}")
}

impl MemoryVault {
    /// A vault holding `password` under the current service name.
    fn with(account: &str, password: &str) -> Self {
        Self::with_service(KEYRING_SERVICE, account, password)
    }

    fn with_service(service: &str, account: &str, password: &str) -> Self {
        let vault = Self::default();
        vault
            .items
            .lock()
            .expect("lock")
            .insert(key(service, account), password.into());
        vault
    }

    fn broken() -> Self {
        Self {
            items: Mutex::default(),
            broken: true,
        }
    }

    fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.items.lock().expect("lock").keys().cloned().collect();
        keys.sort();
        keys
    }
}

impl Vault for MemoryVault {
    fn get(&self, service: &str, account: &str) -> keyring::Result<String> {
        if self.broken {
            return Err(keyring::Error::NoDefaultStore);
        }
        self.items
            .lock()
            .expect("lock")
            .get(&key(service, account))
            .cloned()
            .ok_or(keyring::Error::NoEntry)
    }

    fn set(&self, service: &str, account: &str, password: &str) -> keyring::Result<()> {
        if self.broken {
            return Err(keyring::Error::NoDefaultStore);
        }
        self.items
            .lock()
            .expect("lock")
            .insert(key(service, account), password.into());
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> keyring::Result<()> {
        if self.broken {
            return Err(keyring::Error::NoDefaultStore);
        }
        self.items
            .lock()
            .expect("lock")
            .remove(&key(service, account))
            .map(|_| ())
            .ok_or(keyring::Error::NoEntry)
    }
}

fn server() -> Server {
    Server {
        url: "https://music.example.test".into(),
        username: "ana".into(),
        password_command: None,
    }
}

fn with_command(command: &[&str]) -> Server {
    Server {
        password_command: Some(command.iter().map(|s| (*s).to_owned()).collect()),
        ..server()
    }
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn env_password(_: &str) -> Option<String> {
    Some("from-env".into())
}

fn exposed(found: Option<SecretString>) -> Option<String> {
    found.map(|s| s.expose_secret().to_owned())
}

#[test]
fn environment_variable_beats_command_and_keyring() {
    // The command program does not exist: it would fail if it were run.
    let server = with_command(&["airsonic-no-such-program-xyz"]);
    let vault = MemoryVault::with("ana@https://music.example.test", "from-keyring");
    let found = find_password_with(&server, env_password, &vault).expect("env wins");
    assert_eq!(exposed(found).as_deref(), Some("from-env"));
}

#[cfg(unix)]
#[test]
fn password_command_beats_keyring() {
    let server = with_command(&["printf", "from-command\n"]);
    let vault = MemoryVault::with("ana@https://music.example.test", "from-keyring");
    let found = find_password_with(&server, no_env, &vault).expect("command");
    assert_eq!(exposed(found).as_deref(), Some("from-command"));
}

#[test]
fn keyring_is_used_when_nothing_else_is_configured() {
    let vault = MemoryVault::with("ana@https://music.example.test", "from-keyring");
    let found = find_password_with(&server(), no_env, &vault).expect("keyring");
    assert_eq!(exposed(found).as_deref(), Some("from-keyring"));
}

#[test]
fn empty_environment_variable_does_not_hide_the_keyring() {
    let vault = MemoryVault::with("ana@https://music.example.test", "from-keyring");
    let env = |_: &str| Some(String::new());
    let found = find_password_with(&server(), env, &vault).expect("keyring");
    assert_eq!(exposed(found).as_deref(), Some("from-keyring"));
}

#[test]
fn empty_password_command_falls_back_to_keyring() {
    let server = Server {
        password_command: Some(Vec::new()),
        ..server()
    };
    let vault = MemoryVault::with("ana@https://music.example.test", "from-keyring");
    let found = find_password_with(&server, no_env, &vault).expect("keyring");
    assert_eq!(exposed(found).as_deref(), Some("from-keyring"));
}

#[test]
fn missing_keyring_entry_means_no_password() {
    let vault = MemoryVault::default();
    let found = find_password_with(&server(), no_env, &vault).expect("not an error");
    assert!(found.is_none());
}

#[test]
fn unavailable_keyring_means_no_password_not_an_error() {
    let found = find_password_with(&server(), no_env, &MemoryVault::broken());
    assert!(matches!(found, Ok(None)));
}

#[test]
fn failing_password_command_is_an_error_even_with_a_keyring_entry() {
    let server = with_command(&["airsonic-no-such-program-xyz"]);
    let vault = MemoryVault::with("ana@https://music.example.test", "from-keyring");
    let err = find_password_with(&server, no_env, &vault).expect_err("must not fall back");
    assert!(
        matches!(err, ConfigError::PasswordCommandSpawn { .. }),
        "{err:?}"
    );
}

#[test]
fn store_then_find_uses_one_account_per_server() {
    let vault = MemoryVault::default();
    let secret = SecretString::from("sesame".to_owned());
    store_with(&vault, &server(), &secret).expect("store");
    assert_eq!(
        vault.keys(),
        vec![key(KEYRING_SERVICE, "ana@https://music.example.test")]
    );
    let found = find_password_with(&server(), no_env, &vault).expect("find");
    assert_eq!(exposed(found).as_deref(), Some("sesame"));

    let other_user = Server {
        username: "bob".into(),
        ..server()
    };
    assert!(
        find_password_with(&other_user, no_env, &vault)
            .expect("find")
            .is_none()
    );
}

#[test]
fn storing_with_a_broken_keyring_reports_a_keyring_error() {
    let secret = SecretString::from("sesame".to_owned());
    let err = store_with(&MemoryVault::broken(), &server(), &secret).expect_err("broken");
    assert!(matches!(err, ConfigError::Keyring(_)), "{err:?}");
    assert!(err.to_string().starts_with("keyring error:"));
}

#[test]
fn forget_removes_the_entry_and_tolerates_a_missing_one() {
    let vault = MemoryVault::with("ana@https://music.example.test", "sesame");
    forget_with(&vault, &server()).expect("removes");
    assert!(vault.keys().is_empty());
    forget_with(&vault, &server()).expect("missing entry is fine");
}

#[test]
fn an_entry_under_the_old_service_name_is_copied_and_kept() {
    let account = "ana@https://music.example.test";
    let vault = MemoryVault::with_service(LEGACY_KEYRING_SERVICE, account, "old-secret");
    let found = find_password_with(&server(), no_env, &vault).expect("find");
    assert_eq!(exposed(found).as_deref(), Some("old-secret"));
    assert_eq!(
        vault.keys(),
        vec![
            key(LEGACY_KEYRING_SERVICE, account),
            key(KEYRING_SERVICE, account),
        ]
    );
    // The next lookup reads the copy under the new name.
    let again = find_password_with(&server(), no_env, &vault).expect("find");
    assert_eq!(exposed(again).as_deref(), Some("old-secret"));
}

#[test]
fn the_new_service_name_wins_over_the_old_one() {
    let account = "ana@https://music.example.test";
    let vault = MemoryVault::with("ana@https://music.example.test", "new-secret");
    vault
        .set(LEGACY_KEYRING_SERVICE, account, "old-secret")
        .expect("set");
    let found = find_password_with(&server(), no_env, &vault).expect("find");
    assert_eq!(exposed(found).as_deref(), Some("new-secret"));
}

#[test]
fn a_broken_keyring_finds_no_legacy_password_either() {
    let found = find_password_with(&server(), no_env, &MemoryVault::broken());
    assert!(matches!(found, Ok(None)));
}

#[test]
fn forget_also_removes_the_old_service_entry() {
    let account = "ana@https://music.example.test";
    let vault = MemoryVault::with_service(LEGACY_KEYRING_SERVICE, account, "old-secret");
    forget_with(&vault, &server()).expect("removes");
    assert!(vault.keys().is_empty());
}

#[test]
fn forget_reports_other_keyring_errors() {
    let err = forget_with(&MemoryVault::broken(), &server()).expect_err("broken");
    assert!(matches!(err, ConfigError::Keyring(_)), "{err:?}");
}

#[cfg(unix)]
mod command {
    use super::*;

    fn run(args: &[&str]) -> Result<String, ConfigError> {
        let command: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        run_password_command(&command).map(|s| s.expose_secret().to_owned())
    }

    fn value(args: &[&str]) -> Option<String> {
        run(args).ok()
    }

    #[test]
    fn trailing_newline_is_removed_once() {
        assert_eq!(value(&["printf", "sesame\n"]).as_deref(), Some("sesame"));
    }

    #[test]
    fn output_without_newline_is_used_as_is() {
        assert_eq!(value(&["printf", "sesame"]).as_deref(), Some("sesame"));
    }

    #[test]
    fn crlf_line_ending_is_removed() {
        assert_eq!(value(&["printf", "sesame\r\n"]).as_deref(), Some("sesame"));
    }

    #[test]
    fn only_one_newline_is_removed() {
        assert_eq!(
            value(&["printf", "sesame\n\n"]).as_deref(),
            Some("sesame\n")
        );
    }

    #[test]
    fn empty_output_is_an_error() {
        let err = run(&["true"]).expect_err("empty");
        assert!(matches!(&err, ConfigError::PasswordCommandEmpty { program } if program == "true"));
    }

    #[test]
    fn a_lone_newline_is_empty_output() {
        let err = run(&["printf", "\n"]).expect_err("only a newline");
        assert!(
            matches!(err, ConfigError::PasswordCommandEmpty { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn empty_command_list_is_an_error_without_a_program_name() {
        let err = run_password_command(&[]).expect_err("nothing to run");
        assert!(
            matches!(&err, ConfigError::PasswordCommandEmpty { program } if program.is_empty())
        );
    }

    #[test]
    fn failure_is_reported_without_the_program_output() {
        let err = run(&["sh", "-c", "echo leaked-secret; exit 3"]).expect_err("exit 3");
        assert!(
            matches!(&err, ConfigError::PasswordCommandFailed { program, .. } if program == "sh")
        );
        let message = err.to_string();
        assert!(!message.contains("leaked-secret"), "{message}");
        assert!(message.contains("sh"));
    }

    #[test]
    fn missing_program_is_a_spawn_error_naming_the_program() {
        let err = run(&["airsonic-no-such-program-xyz", "arg"]).expect_err("missing");
        assert!(
            matches!(&err, ConfigError::PasswordCommandSpawn { program, .. } if program == "airsonic-no-such-program-xyz")
        );
    }

    #[test]
    fn non_utf8_output_is_rejected() {
        let err = run(&["printf", "\\377\\n"]).expect_err("binary");
        assert!(
            matches!(err, ConfigError::PasswordCommandOutput { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn command_runs_without_a_shell() {
        // A shell would expand $HOME; running the program directly prints it literally.
        assert_eq!(value(&["printf", "%s", "$HOME"]).as_deref(), Some("$HOME"));
    }
}
