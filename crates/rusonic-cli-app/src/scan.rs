//! The empty library and the server scan offered for it.

use std::time::Duration;

use rusonic_cli_domain::{ScanStatus, scan_done, scan_failed};

use crate::update::{fetch, reload_library, toast};
use crate::{Action, Effect, Items, Load, Request, Section, State};

/// Time between two looks at a running scan.
const POLL: Duration = Duration::from_secs(1);
/// A server may answer "not scanning" before its scan has begun, so that is
/// only believed after this long.
const GRACE: Duration = Duration::from_secs(3);
/// Failed looks in a row before giving up.
const PATIENCE: u8 = 3;

/// Why the library on screen has nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vacancy {
    /// The server has nothing: a scan may help.
    Library,
    /// The user hid some folders; what is left has nothing.
    Hidden,
    /// Still finding out which of the two.
    Checking,
}

/// The scan the user asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scan {
    /// Waiting for the user to confirm.
    Asking,
    /// Confirmed and followed until it ends.
    Running(Progress),
}

/// How far a confirmed scan has gone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Items the server has scanned.
    pub count: u64,
    /// The request in flight.
    generation: Option<u64>,
    /// Time until the next look.
    wait: Duration,
    /// Time since it was confirmed.
    elapsed: Duration,
    /// The server has said it is scanning.
    seen: bool,
    /// The server has answered at least once.
    answered: bool,
    failures: u8,
}

impl State {
    /// Why the page on screen is empty, if it is the top of the library.
    pub fn vacancy(&self) -> Option<Vacancy> {
        let library = matches!(
            self.section,
            Section::Artists | Section::Albums | Section::Random
        );
        let stack = &self.stacks[self.section.index()];
        let [page] = stack.as_slice() else {
            return None;
        };
        if !library || !matches!(&page.content, Load::Ready(items) if items.is_empty()) {
            return None;
        }
        let hidden = &self.hidden_folders;
        let mut roots = self.music_folders.iter();
        Some(if roots.any(|r| hidden.contains(r.id.as_str())) {
            Vacancy::Hidden
        } else if !hidden.is_empty() && self.folders_fetch.is_some() {
            Vacancy::Checking
        } else {
            Vacancy::Library
        })
    }
}

/// Telling an empty library from hidden folders takes the server's roots.
/// They are asked for once: a failure must not repeat the request for ever.
pub(crate) fn check_folders(state: &mut State, fx: &mut Vec<Effect>) {
    if state.vacancy() == Some(Vacancy::Library)
        && !state.hidden_folders.is_empty()
        && state.music_folders.is_empty()
        && state.folders_fetch.is_none()
        && !state.roots_checked
    {
        state.roots_checked = true;
        state.folders_fetch = Some(fetch(state, Request::MusicFolders, fx));
    }
}

/// Asks for confirmation, when a scan is on offer.
pub(crate) fn offer(state: &mut State) {
    if state.scan.is_none() && state.vacancy() == Some(Vacancy::Library) {
        state.scan = Some(Scan::Asking);
        state.full = false;
        state.help = false;
    }
}

/// Handles what belongs to the open question; returns whether it did.
pub(crate) fn in_question(state: &mut State, action: Action, fx: &mut Vec<Effect>) -> bool {
    if state.scan != Some(Scan::Asking) {
        return false;
    }
    match action {
        Action::Enter => {
            let generation = fetch(state, Request::StartScan, fx);
            state.scan = Some(Scan::Running(Progress {
                generation: Some(generation),
                ..Progress::default()
            }));
        }
        Action::Back => state.scan = None,
        // These would act on what the question covers.
        Action::Up
        | Action::Down
        | Action::Top
        | Action::Bottom
        | Action::PageUp
        | Action::PageDown
        | Action::FocusNext
        | Action::FocusPrev
        | Action::Append
        | Action::PlayNext
        | Action::Remove
        | Action::Focus(_)
        | Action::Select(..)
        | Action::Scroll(..)
        | Action::ScanLibrary
        | Action::ToggleFavorite
        | Action::Rate
        | Action::SetRating(_)
        | Action::ContextMenu => {}
        a if a.edits_playlists() => {}
        // Anything that changes the view drops the question.
        Action::Search
        | Action::Help
        | Action::FullScreen
        | Action::Ambient
        | Action::Gallery
        | Action::OpenSettings
        | Action::ToggleBrowse
        | Action::Go(_) => {
            state.scan = None;
            return false;
        }
        _ => return false,
    }
    true
}

/// Lets time pass, looking at the scan again when it is due.
pub(crate) fn tick(state: &mut State, dt: Duration, fx: &mut Vec<Effect>) {
    let Some(Scan::Running(mut progress)) = state.scan else {
        return;
    };
    progress.elapsed += dt;
    if progress.generation.is_none() {
        progress.wait = progress.wait.saturating_sub(dt);
        if progress.wait.is_zero() {
            progress.generation = Some(fetch(state, Request::ScanStatus, fx));
        }
    }
    state.scan = Some(Scan::Running(progress));
}

/// Takes the reply to a scan request; returns whether it was one.
pub(crate) fn loaded(
    state: &mut State,
    generation: u64,
    result: &Result<Items, String>,
    fx: &mut Vec<Effect>,
) -> bool {
    let Some(Scan::Running(mut progress)) = state.scan else {
        return false;
    };
    if progress.generation != Some(generation) {
        return false;
    }
    progress.generation = None;
    progress.wait = POLL;
    match result {
        Ok(Items::Scan(ScanStatus { scanning, count })) => {
            progress.count = *count;
            progress.failures = 0;
            progress.answered = true;
            progress.seen |= *scanning;
            if !scanning && (progress.seen || progress.elapsed >= GRACE) {
                state.scan = None;
                toast(state, scan_done(state.lang, *count));
                reload_library(state, fx);
                return true;
            }
        }
        Ok(_) => {}
        Err(why) => {
            progress.failures += 1;
            // With no answer at all, the scan was never started.
            if !progress.answered || progress.failures >= PATIENCE {
                state.scan = None;
                toast(state, scan_failed(state.lang, why));
                return true;
            }
        }
    }
    state.scan = Some(Scan::Running(progress));
    true
}

#[cfg(test)]
mod tests;
