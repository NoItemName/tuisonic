//! Domain models and the traits every backend implements. No I/O here.

mod group;
mod i18n;
mod mark;
mod model;
mod playback;
mod player;
mod playlist;
mod profile;
mod reason;
mod source;
mod theme;

pub use group::*;
pub use i18n::*;
pub use mark::*;
pub use model::*;
pub use playback::*;
pub use player::*;
pub use playlist::*;
pub use profile::*;
pub use reason::*;
pub use source::*;
pub use theme::*;

#[cfg(test)]
mod tests;
