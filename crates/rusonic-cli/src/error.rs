//! Errors of the command line: anything that can be told to the user.

use std::error::Error as StdError;
use std::fmt::Write;

use rusonic_cli_config::ConfigError;
use rusonic_cli_domain::{Lang, SourceError, cause as cause_line};
use rusonic_cli_player::PlayerError;

/// Any error, with its causes.
pub(crate) type Error = Box<dyn StdError + Send + Sync>;

pub(crate) type Result<T, E = Error> = std::result::Result<T, E>;

/// Returns early with a formatted message as the error.
macro_rules! bail {
    ($($message:tt)*) => {
        return Err(format!($($message)*).into())
    };
}
pub(crate) use bail;

/// The text of one error in `lang`, if it is one of ours; as it is otherwise.
fn localized(error: &(dyn StdError + 'static), lang: Lang) -> String {
    if let Some(error) = error.downcast_ref::<ConfigError>() {
        error.message(lang)
    } else if let Some(error) = error.downcast_ref::<SourceError>() {
        error.message(lang)
    } else if let Some(error) = error.downcast_ref::<PlayerError>() {
        error.message(lang)
    } else {
        error.to_string()
    }
}

/// The message to show: the error, then the causes it does not mention itself.
pub(crate) fn report(error: &(dyn StdError + 'static), lang: Lang) -> String {
    let mut text = format!("Error: {}", localized(error, lang));
    let mut next = error.source();
    while let Some(error) = next {
        let message = localized(error, lang);
        if !text.contains(&message) {
            let _ = write!(text, "\n  {}", cause_line(lang, &message));
        }
        next = error.source();
    }
    text
}

#[cfg(test)]
mod tests;
