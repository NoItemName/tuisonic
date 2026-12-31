//! Password lookup (environment, `password_command`, keyring) and keyring storage.

use std::process::Command;

use secrecy::{ExposeSecret, SecretString};

use crate::config::{Server, non_empty, non_empty_env};
use crate::error::ConfigError;

const ENV_PASSWORD: &str = "AIRSONIC_PASSWORD";
const KEYRING_SERVICE: &str = "rusonic-cli";
/// The service name before the rename; entries under it are copied over on first use.
const LEGACY_KEYRING_SERVICE: &str = "airsonic-cli";

/// The system keyring behind a seam, so tests never touch the real one.
pub(crate) trait Vault {
    fn get(&self, service: &str, account: &str) -> keyring::Result<String>;
    fn set(&self, service: &str, account: &str, password: &str) -> keyring::Result<()>;
    fn delete(&self, service: &str, account: &str) -> keyring::Result<()>;
}

/// The keyring of the operating system.
struct SystemKeyring;

impl Vault for SystemKeyring {
    fn get(&self, service: &str, account: &str) -> keyring::Result<String> {
        keyring::Entry::new(service, account)?.get_password()
    }

    fn set(&self, service: &str, account: &str, password: &str) -> keyring::Result<()> {
        keyring::Entry::new(service, account)?.set_password(password)
    }

    fn delete(&self, service: &str, account: &str) -> keyring::Result<()> {
        keyring::Entry::new(service, account)?.delete_credential()
    }
}

/// Finds the password: `AIRSONIC_PASSWORD`, then `password_command`, then the keyring.
/// A missing entry or an unavailable keyring yields `Ok(None)`.
pub fn find_password(server: &Server) -> Result<Option<SecretString>, ConfigError> {
    find_password_with(server, non_empty_env, &SystemKeyring)
}

/// [`find_password`] with the environment and the keyring injected.
pub(crate) fn find_password_with(
    server: &Server,
    env: impl Fn(&str) -> Option<String>,
    vault: &dyn Vault,
) -> Result<Option<SecretString>, ConfigError> {
    if let Some(value) = non_empty(env(ENV_PASSWORD)) {
        return Ok(Some(SecretString::from(value)));
    }
    if let Some(command) = server.password_command.as_deref().filter(|c| !c.is_empty()) {
        return run_password_command(command).map(Some);
    }
    Ok(stored(vault, &account(server)).map(SecretString::from))
}

/// The keyring password for `account`. When only the entry of the old service
/// name exists, it is copied to the new one; the old entry is kept.
fn stored(vault: &dyn Vault, account: &str) -> Option<String> {
    if let Ok(password) = vault.get(KEYRING_SERVICE, account) {
        return Some(password);
    }
    let password = vault.get(LEGACY_KEYRING_SERVICE, account).ok()?;
    // A failed copy changes nothing: the next run finds the old entry again.
    let _ = vault.set(KEYRING_SERVICE, account, &password);
    Some(password)
}

/// Stores the password in the system keyring for this server.
pub fn store_password(server: &Server, password: &SecretString) -> Result<(), ConfigError> {
    store_with(&SystemKeyring, server, password)
}

pub(crate) fn store_with(
    vault: &dyn Vault,
    server: &Server,
    password: &SecretString,
) -> Result<(), ConfigError> {
    vault.set(KEYRING_SERVICE, &account(server), password.expose_secret())?;
    Ok(())
}

/// Removes the keyring password for this server; a missing entry is not an error.
/// The entry under the old service name goes too, so that it is not copied back.
pub fn forget_password(server: &Server) -> Result<(), ConfigError> {
    forget_with(&SystemKeyring, server)
}

pub(crate) fn forget_with(vault: &dyn Vault, server: &Server) -> Result<(), ConfigError> {
    let account = account(server);
    let removed = match vault.delete(KEYRING_SERVICE, &account) {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(err) => Err(err.into()),
    };
    let _ = vault.delete(LEGACY_KEYRING_SERVICE, &account);
    removed
}

fn account(server: &Server) -> String {
    format!("{}@{}", server.username, server.url)
}

/// Runs the command directly (no shell) and returns its stdout minus one trailing newline.
pub(crate) fn run_password_command(command: &[String]) -> Result<SecretString, ConfigError> {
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

#[cfg(test)]
mod tests;
