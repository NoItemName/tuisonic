//! Application state, messages, effects and the play queue. No ratatui.

mod queue;
mod scan;
mod settings;
mod state;
mod update;

pub use queue::*;
pub use scan::{Progress, Scan, Vacancy};
pub use settings::Settings;
pub use state::*;
pub use update::update;

#[cfg(test)]
mod tests;
