//! Errors of the command line: anything that can be told to the user.

use std::error::Error as StdError;
use std::fmt::Write;

use acli_domain::{Lang, cause as cause_line};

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

/// The message to show: the error, then the causes it does not mention itself.
pub(crate) fn report(error: &(dyn StdError + 'static), lang: Lang) -> String {
    let mut text = format!("Error: {error}");
    let mut next = error.source();
    while let Some(error) = next {
        let message = error.to_string();
        if !text.contains(&message) {
            let _ = write!(text, "\n  {}", cause_line(lang, &message));
        }
        next = error.source();
    }
    text
}

#[cfg(test)]
mod tests;
