//! The lyrics of the song in the full screen view.

use std::time::Duration;

use tuisonic_domain::{LyricLine, Lyrics, SongId};

use crate::{Action, Effect, Focus, Load, Request, State, update::fetch};

/// What is known and shown of the lyrics.
#[derive(Debug, Default)]
pub struct LyricsPane {
    /// The full screen view shows the words.
    pub show: bool,
    /// First visible row of words without timing, kept in range by the view.
    pub scroll: usize,
    /// The words of the song asked for last; `Ready(None)` if it has none.
    pub content: Option<Load<Option<Lyrics>>>,
    song: Option<SongId>,
    generation: u64,
}

impl State {
    /// Whether the lyrics are on screen.
    pub fn lyrics_open(&self) -> bool {
        self.full && self.lyrics.show
    }

    /// The timed lyrics on screen, once they are here.
    pub fn lyrics_text(&self) -> Option<&Lyrics> {
        match &self.lyrics.content {
            Some(Load::Ready(found)) => found.as_ref(),
            _ => None,
        }
    }

    /// The line being sung, while the lyrics are on screen.
    pub fn lyric_line(&self) -> Option<usize> {
        let lyrics = self.lyrics_text().filter(|_| self.lyrics_open())?;
        lyrics.line_at(self.status.position)
    }

    /// Whether somebody is singing now, going by the timed words of the
    /// current song, if they are at hand.
    pub fn singing(&self) -> bool {
        let current = self.queue.current_entry().map(|e| &e.song.id);
        current.is_some()
            && current == self.lyrics.song.as_ref()
            && self
                .lyrics_text()
                .is_some_and(|lyrics| sung_at(lyrics, self.status.position))
    }
}

/// How long a line is sung for, unless the next one comes first.
const SUNG: Duration = Duration::from_secs(8);
/// A shorter silence between lines is a breath, not the end of the singing.
const BREATH: Duration = Duration::from_secs(4);

/// Whether a line has words, and not only spaces, notes or dots that stand for
/// music without voice.
fn has_words(line: &LyricLine) -> bool {
    line.text.chars().any(char::is_alphanumeric)
}

/// Whether `position` falls in a sung stretch. It depends on nothing else, so
/// the answer does not flicker, whatever way the song got there.
fn sung_at(lyrics: &Lyrics, position: Duration) -> bool {
    let Some(at) = lyrics.line_at(position) else {
        return false;
    };
    let (past, coming) = lyrics.lines.split_at(at + 1);
    // The last line with words, and when it stopped being sung.
    let Some(last) = past.iter().rposition(has_words) else {
        return false;
    };
    let start = |line: &LyricLine| line.at.unwrap_or_default();
    let mut end = start(&past[last]) + SUNG;
    if let Some(next) = lyrics.lines.get(last + 1) {
        end = end.min(start(next));
    }
    position < end
        || coming
            .iter()
            .find(|line| has_words(line))
            .is_some_and(|next| start(next) <= end + BREATH)
}

/// Shows or hides the lyrics, opening the full screen view if needed.
pub(crate) fn toggle(state: &mut State) {
    if state.full {
        state.lyrics.show = !state.lyrics.show;
    } else {
        state.full = true;
        state.lyrics.show = true;
        state.help = false;
    }
    // Looking again is asking again.
    if matches!(state.lyrics.content, Some(Load::Failed(_))) {
        state.lyrics.song = None;
    }
}

/// Handles the keys that move through the lyrics; returns whether it did.
pub(crate) fn scroll(state: &mut State, action: Action) -> bool {
    if !state.lyrics_open() || state.help {
        return false;
    }
    let page = state.page_rows.max(1) as isize;
    let by = match action {
        Action::Up => -1,
        Action::Down => 1,
        Action::PageUp => -page,
        Action::PageDown => page,
        Action::Top => isize::MIN,
        Action::Bottom => isize::MAX,
        Action::Scroll(Focus::List, by) => by,
        _ => return false,
    };
    state.lyrics.scroll = state.lyrics.scroll.saturating_add_signed(by);
    true
}

/// Asks for the words of the current song if they are on screen and are not
/// those at hand.
pub(crate) fn sync(state: &mut State, fx: &mut Vec<Effect>) {
    if !state.lyrics_open() {
        return;
    }
    let song = state.queue.current_entry().map(|e| &e.song);
    if song.map(|s| &s.id) == state.lyrics.song.as_ref() {
        return;
    }
    let song = song.cloned();
    state.lyrics.scroll = 0;
    state.lyrics.song = song.as_ref().map(|s| s.id.clone());
    let Some(song) = song else {
        state.lyrics.content = None;
        return;
    };
    state.lyrics.generation = fetch(state, Request::Lyrics(Box::new(song)), fx);
    state.lyrics.content = Some(Load::Loading);
}

/// Takes a reply to the request for lyrics; returns whether it was one.
pub(crate) fn loaded(
    state: &mut State,
    generation: u64,
    result: &Result<crate::Items, String>,
) -> bool {
    if generation != state.lyrics.generation {
        return false;
    }
    state.lyrics.content = Some(match result {
        Ok(crate::Items::Lyrics(found)) => Load::Ready(found.clone()),
        Ok(_) => Load::Ready(None),
        Err(e) => Load::Failed(e.clone()),
    });
    true
}
