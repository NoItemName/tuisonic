//! Domain models and the traits every backend implements. No I/O here.

mod model;
mod player;
mod source;

pub use model::*;
pub use player::*;
pub use source::*;

#[cfg(test)]
mod tests;
