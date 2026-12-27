//! Password lookup (environment, `password_command`, keyring) and keyring storage.

use std::process::Command;

use secrecy::{ExposeSecret, SecretString};

use crate::config::{Server, non_empty_env};
use crate::error::ConfigError;

const ENV_PASSWORD: &str = "AIRSONIC_PASSWORD";
const KEYRING_SERVICE: &str = "airsonic-cli";

/// Finds the password: `AIRSONIC_PASSWORD`, then `password_command`, then the keyring.
/// A missing entry or an unavailable keyring yields `Ok(None)`.
pub fn find_password(server: &Server) -> Result<Option<SecretString>, ConfigError> {
    if let Some(value) = non_empty_env(ENV_PASSWORD) {
        return Ok(Some(SecretString::from(value)));
    }
    if let Some(command) = server.password_command.as_deref().filter(|c| !c.is_empty()) {
        return run_password_command(command).map(Some);
    }
    Ok(read_keyring(server).map(SecretString::from))
}

/// Stores the password in the system keyring for this server.
pub fn store_password(server: &Server, password: &SecretString) -> Result<(), ConfigError> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, &account(server))?;
    entry.set_password(password.expose_secret())?;
    Ok(())
}

/// Removes the keyring password for this server; a missing entry is not an error.
pub fn forget_password(server: &Server) -> Result<(), ConfigError> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, &account(server))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(err) => Err(err.into()),
    }
}

fn account(server: &Server) -> String {
    format!("{}@{}", server.username, server.url)
}

/// Any keyring failure is treated as "no password stored".
fn read_keyring(server: &Server) -> Option<String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, &account(server)).ok()?;
    entry.get_password().ok()
}

/// Runs the command directly (no shell) and returns its stdout minus one trailing newline.
fn run_password_command(command: &[String]) -> Result<SecretString, ConfigError> {
    let Some((program, args)) = command.split_first() else {
        return Err(ConfigError::PasswordCommandEmpty {
            program: String::new(),
        });
    };
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|source| ConfigError::PasswordCommandSpawn {
            program: program.clone(),
            source,
        })?;
    if !output.status.success() {
        return Err(ConfigError::PasswordCommandFailed {
            program: program.clone(),
            status: output.status.to_string(),
        });
    }
    let text =
        String::from_utf8(output.stdout).map_err(|_| ConfigError::PasswordCommandOutput {
            program: program.clone(),
        })?;
    let line = text
        .strip_suffix('\n')
        .map(|t| t.strip_suffix('\r').unwrap_or(t))
        .unwrap_or(text.as_str());
    if line.is_empty() {
        return Err(ConfigError::PasswordCommandEmpty {
            program: program.clone(),
        });
    }
    Ok(SecretString::from(line.to_owned()))
}
