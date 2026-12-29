//! Domain models and the traits every backend implements. No I/O here.

mod i18n;
mod model;
mod player;
mod profile;
mod reason;
mod source;
mod theme;

pub use i18n::*;
pub use model::*;
pub use player::*;
pub use profile::*;
pub use reason::*;
pub use source::*;
pub use theme::*;

#[cfg(test)]
mod tests;
