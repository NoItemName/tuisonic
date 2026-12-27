//! Application state, messages, effects and the play queue. No ratatui.

mod queue;
mod state;
mod update;

pub use queue::*;
pub use state::*;
pub use update::update;
