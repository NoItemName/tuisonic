//! Editing playlists: the dialogs, what is sent and what comes back.
//!
//! Nothing is changed on screen ahead of the server: a list shows what was
//! last read from it. Only one write per list is on its way at a time.

use acli_domain::{
    Playlist, PlaylistEdit, PlaylistId, PlaylistJob, PlaylistNow, PlaylistReport, PlaylistResult,
    Song, SongId, SourceError, Text, playlist_failed, playlist_outcome,
};

use crate::update::{fetch, toast};
use crate::{Action, Effect, Focus, Items, Load, Request, Row, Section, State, Subject, marks};

/// The entry of an open playlist being acted on, and the list as it looked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Within {
    /// The playlist.
    pub id: PlaylistId,
    /// Its name.
    pub name: String,
    /// Position of the entry.
    pub index: usize,
    /// Every entry on screen.
    pub seen: Vec<SongId>,
}

/// The choice of the list that gets some songs.
#[derive(Debug)]
pub struct Picker {
    /// What will be added; some have to be asked for first.
    pub songs: Load<Vec<SongId>>,
    /// The lists that can be changed. Set once, so that rows do not move.
    pub lists: Load<Vec<Playlist>>,
    /// Highlighted row: 0 is a new list.
    pub cursor: usize,
    songs_from: Option<u64>,
    lists_from: u64,
}

impl Picker {
    /// The lists offered under the row of a new one.
    pub fn offered(&self) -> &[Playlist] {
        match &self.lists {
            Load::Ready(lists) => lists,
            _ => &[],
        }
    }
}

/// What a name is being typed for.
#[derive(Debug)]
pub enum Naming {
    /// A new list with these songs.
    New(Vec<SongId>),
    /// Another name for a list.
    Rename {
        /// Which one.
        id: PlaylistId,
        /// Its name now.
        seen: String,
    },
}

/// A question over the view.
#[derive(Debug)]
pub enum Dialog {
    /// Which list to add to.
    Pick(Picker),
    /// The name of a list.
    Name {
        /// What it is for.
        naming: Naming,
        /// What was typed.
        text: String,
    },
    /// Whether to delete a list.
    Delete {
        /// Which one.
        id: PlaylistId,
        /// Its name.
        name: String,
        /// Its songs, when known.
        count: Option<u32>,
        /// Its entries, if it is open.
        seen: Option<Vec<SongId>>,
        /// "Yes" is highlighted; it starts on "no".
        yes: bool,
    },
}

impl Action {
    /// Whether it starts a change to a playlist.
    pub(crate) fn edits_playlists(self) -> bool {
        matches!(
            self,
            Self::AddToPlaylist
                | Self::AddQueueToPlaylist
                | Self::NewPlaylist
                | Self::RenamePlaylist
                | Self::DeletePlaylist
                | Self::RemoveFromPlaylist
                | Self::MoveUp
                | Self::MoveDown
        )
    }
}

impl State {
    /// Whether the dialog wants the keyboard for typing.
    pub fn naming(&self) -> bool {
        matches!(self.dialog, Some(Dialog::Name { .. }))
    }

    /// The playlist a key acts on: the open one, or the one under the cursor.
    pub(crate) fn target_list(&self) -> Option<Playlist> {
        if self.full || self.focus != Focus::List || self.section == Section::Queue {
            return None;
        }
        let page = self.page()?;
        if let Request::PlaylistSongs(id) = &page.request {
            return self.playlists.iter().find(|p| p.id == *id).cloned();
        }
        match &page.content {
            Load::Ready(items) => match items.row(page.cursor) {
                Some(Row::Playlist(p)) => Some(p.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// The entry under the cursor of an open list that can be changed.
    pub(crate) fn within(&self) -> Option<Within> {
        if self.full || self.focus != Focus::List || self.section == Section::Queue {
            return None;
        }
        let page = self.page()?;
        let Request::PlaylistSongs(id) = &page.request else {
            return None;
        };
        let Load::Ready(Items::Songs(songs)) = &page.content else {
            return None;
        };
        let list = self.playlists.iter().find(|p| p.id == *id);
        if page.cursor >= songs.len() || list.is_some_and(|p| p.read_only) {
            return None;
        }
        Some(Within {
            id: id.clone(),
            name: list.map_or_else(|| page.title.clone(), |p| p.name.clone()),
            index: page.cursor,
            seen: songs.iter().map(|s| s.id.clone()).collect(),
        })
    }
}

fn job_key(job: &PlaylistJob) -> Option<PlaylistId> {
    match job {
        PlaylistJob::Create { .. } => None,
        PlaylistJob::Edit { id, .. } => Some(id.clone()),
    }
}

/// Sends a write unless one for the same list is still unanswered.
fn send(state: &mut State, job: PlaylistJob, fx: &mut Vec<Effect>) -> bool {
    if !state.playlist_writes.insert(job_key(&job)) {
        toast(state, Text::PlaylistBusy.get(state.lang));
        return false;
    }
    fx.push(Effect::Playlist(job));
    true
}

fn pick(
    state: &mut State,
    songs: Load<Vec<SongId>>,
    request: Option<Request>,
    fx: &mut Vec<Effect>,
) {
    let songs_from = request.map(|r| fetch(state, r, fx));
    let lists_from = fetch(state, Request::Playlists, fx);
    state.typing = false;
    state.help = false;
    state.dialog = Some(Dialog::Pick(Picker {
        songs,
        lists: Load::Loading,
        cursor: 0,
        songs_from,
        lists_from,
    }));
}

fn ids(songs: &[Song]) -> Vec<SongId> {
    songs.iter().map(|s| s.id.clone()).collect()
}

/// Whether the row holds songs that can go to a list.
pub(crate) fn has_songs(subject: &Subject) -> bool {
    !matches!(subject, Subject::Artist(_) | Subject::MusicFolder(_))
}

/// Offers the lists for the songs of a row.
pub(crate) fn add_subject(state: &mut State, subject: &Subject, fx: &mut Vec<Effect>) {
    let request = match subject {
        Subject::Song { song, .. } => {
            return pick(state, Load::Ready(vec![song.id.clone()]), None, fx);
        }
        Subject::Album(a) => Request::AlbumSongs(a.id.clone()),
        Subject::Folder(f) => Request::FolderSongs(f.id.clone()),
        Subject::Playlist(p) => Request::PlaylistSongs(p.id.clone()),
        Subject::Artist(_) | Subject::MusicFolder(_) => return,
    };
    pick(state, Load::Loading, Some(request), fx);
}

/// Offers the lists for the whole queue.
pub(crate) fn add_queue(state: &mut State, fx: &mut Vec<Effect>) {
    let songs: Vec<SongId> = state
        .queue
        .entries
        .iter()
        .map(|e| e.song.id.clone())
        .collect();
    if songs.is_empty() {
        return toast(state, Text::NoSongsToAdd.get(state.lang));
    }
    pick(state, Load::Ready(songs), None, fx);
}

/// Asks the name of an empty new list.
pub(crate) fn new_list(state: &mut State) {
    state.typing = false;
    state.help = false;
    state.dialog = Some(Dialog::Name {
        naming: Naming::New(Vec::new()),
        text: String::new(),
    });
}

fn refuse(state: &mut State, list: &Playlist) {
    let job = PlaylistJob::Create {
        name: list.name.clone(),
        songs: Vec::new(),
    };
    let text = playlist_outcome(state.lang, &job, &PlaylistResult::ReadOnly);
    toast(state, text);
}

/// Asks for another name.
pub(crate) fn rename(state: &mut State, list: &Playlist) {
    if list.read_only {
        return refuse(state, list);
    }
    state.typing = false;
    state.help = false;
    state.dialog = Some(Dialog::Name {
        naming: Naming::Rename {
            id: list.id.clone(),
            seen: list.name.clone(),
        },
        text: list.name.clone(),
    });
}

/// Asks before deleting.
pub(crate) fn delete(state: &mut State, list: &Playlist) {
    if list.read_only {
        return refuse(state, list);
    }
    let seen = state
        .page()
        .and_then(|page| match (&page.request, &page.content) {
            (Request::PlaylistSongs(id), Load::Ready(Items::Songs(songs))) if *id == list.id => {
                Some(ids(songs))
            }
            _ => None,
        });
    state.typing = false;
    state.help = false;
    state.dialog = Some(Dialog::Delete {
        id: list.id.clone(),
        name: list.name.clone(),
        count: list.song_count,
        seen,
        yes: false,
    });
}

/// Says why the entries of the open list cannot be changed, if it is not the
/// user's.
pub(crate) fn refuse_entries(state: &mut State) {
    let open = matches!(
        state.page().map(|p| &p.request),
        Some(Request::PlaylistSongs(_))
    );
    if let Some(list) = state.target_list().filter(|p| open && p.read_only) {
        refuse(state, &list);
    }
}

/// Takes one entry out of the open list.
pub(crate) fn remove(state: &mut State, within: Within, fx: &mut Vec<Effect>) {
    let edit = PlaylistEdit::Remove {
        seen: within.seen,
        index: within.index,
    };
    let job = PlaylistJob::Edit {
        id: within.id,
        name: within.name,
        edit,
    };
    send(state, job, fx);
}

/// Moves one entry of the open list a place up or down.
pub(crate) fn shift(state: &mut State, within: Within, down: bool, fx: &mut Vec<Effect>) {
    let from = within.index;
    let to = if down {
        Some(from + 1).filter(|to| *to < within.seen.len())
    } else {
        from.checked_sub(1)
    };
    let Some(to) = to else { return };
    let edit = PlaylistEdit::Move {
        seen: within.seen,
        from,
        to,
    };
    let job = PlaylistJob::Edit {
        id: within.id,
        name: within.name,
        edit,
    };
    send(state, job, fx);
}

/// Takes the row `index` of the picker or of the delete question.
fn choose(state: &mut State, index: usize, fx: &mut Vec<Effect>) {
    match state.dialog.take() {
        Some(Dialog::Pick(mut picker)) => {
            let list = index.checked_sub(1).map(|i| picker.offered().get(i));
            let songs = match &picker.songs {
                Load::Ready(songs) if !songs.is_empty() => songs.clone(),
                other => {
                    let text = match other {
                        Load::Loading => Text::Loading.get(state.lang).into(),
                        Load::Failed(why) => why.clone(),
                        Load::Ready(_) => Text::NoSongsToAdd.get(state.lang).into(),
                    };
                    toast(state, text);
                    state.dialog = Some(Dialog::Pick(picker));
                    return;
                }
            };
            match list {
                None => {
                    state.dialog = Some(Dialog::Name {
                        naming: Naming::New(songs),
                        text: String::new(),
                    });
                }
                Some(Some(list)) => {
                    let job = PlaylistJob::Edit {
                        id: list.id.clone(),
                        name: list.name.clone(),
                        edit: PlaylistEdit::Add(songs),
                    };
                    if !send(state, job, fx) {
                        picker.cursor = index;
                        state.dialog = Some(Dialog::Pick(picker));
                    }
                }
                Some(None) => state.dialog = Some(Dialog::Pick(picker)),
            }
        }
        Some(Dialog::Delete {
            id,
            name,
            count,
            seen,
            yes,
        }) => {
            // Row 0 is "yes"; any other one closes the question.
            if index == 0 {
                let edit = PlaylistEdit::Delete {
                    seen_name: name.clone(),
                    seen_count: count,
                    seen: seen.clone(),
                };
                let job = PlaylistJob::Edit {
                    id: id.clone(),
                    name: name.clone(),
                    edit,
                };
                if !send(state, job, fx) {
                    state.dialog = Some(Dialog::Delete {
                        id,
                        name,
                        count,
                        seen,
                        yes,
                    });
                }
            }
        }
        other => state.dialog = other,
    }
}

/// Enter on the dialog.
fn accept(state: &mut State, fx: &mut Vec<Effect>) {
    match &state.dialog {
        Some(Dialog::Pick(picker)) => {
            let cursor = picker.cursor;
            choose(state, cursor, fx);
        }
        Some(Dialog::Delete { yes, .. }) => {
            let index = usize::from(!*yes);
            choose(state, index, fx);
        }
        Some(Dialog::Name { naming, text }) => {
            let name = text.trim().to_owned();
            if name.is_empty() {
                return toast(state, Text::NameNeeded.get(state.lang));
            }
            let job = match naming {
                Naming::New(songs) => PlaylistJob::Create {
                    name,
                    songs: songs.clone(),
                },
                Naming::Rename { seen, .. } if *seen == name => {
                    state.dialog = None;
                    return;
                }
                Naming::Rename { id, seen } => PlaylistJob::Edit {
                    id: id.clone(),
                    name: seen.clone(),
                    edit: PlaylistEdit::Rename {
                        seen: seen.clone(),
                        name,
                    },
                },
            };
            // A refused one keeps the dialog, so the name is not lost.
            if send(state, job, fx) {
                state.dialog = None;
            }
        }
        None => {}
    }
}

/// Moves the highlight.
fn step(state: &mut State, delta: isize) {
    match &mut state.dialog {
        Some(Dialog::Pick(picker)) => {
            let last = picker.offered().len() as isize;
            let to = (picker.cursor as isize).saturating_add(delta);
            picker.cursor = to.clamp(0, last) as usize;
        }
        // "Yes" is the upper one.
        Some(Dialog::Delete { yes, .. }) => *yes = delta < 0,
        _ => {}
    }
}

/// Handles what belongs to the open dialog; returns whether it did.
pub(crate) fn in_dialog(state: &mut State, action: Action, fx: &mut Vec<Effect>) -> bool {
    if state.dialog.is_none() {
        return false;
    }
    match action {
        Action::Back => state.dialog = None,
        Action::Enter => accept(state, fx),
        Action::DialogChoose(i) => choose(state, i, fx),
        Action::DialogChar(c) => {
            if let Some(Dialog::Name { text, .. }) = &mut state.dialog {
                text.push(c);
            }
        }
        Action::DialogErase => {
            if let Some(Dialog::Name { text, .. }) = &mut state.dialog {
                text.pop();
            }
        }
        Action::Up => step(state, -1),
        Action::Down => step(state, 1),
        Action::PageUp => step(state, -10),
        Action::PageDown => step(state, 10),
        Action::Top => step(state, isize::MIN / 2),
        Action::Bottom => step(state, isize::MAX / 2),
        Action::Scroll(_, delta) => step(state, delta),
        Action::FocusNext | Action::FocusPrev => {
            if let Some(Dialog::Delete { yes, .. }) = &mut state.dialog {
                *yes = !*yes;
            }
        }
        // Anything that changes the view drops the dialog.
        Action::Search
        | Action::Help
        | Action::FullScreen
        | Action::Lyrics
        | Action::Ambient
        | Action::Gallery
        | Action::OpenSettings
        | Action::CommandPalette
        | Action::ScanLibrary
        | Action::ToggleBrowse
        | Action::Go(_) => {
            state.dialog = None;
            return false;
        }
        // These would act on what the dialog covers.
        Action::Append
        | Action::PlayNext
        | Action::Remove
        | Action::Focus(_)
        | Action::Select(..)
        | Action::Crumb(_)
        | Action::ToggleFavorite
        | Action::Rate
        | Action::SetRating(_)
        | Action::ContextMenu => {}
        other if other.edits_playlists() => {}
        // Playback goes on as usual.
        _ => return false,
    }
    true
}

/// Takes what the picker asked for; returns whether it was that.
pub(crate) fn loaded(state: &mut State, generation: u64, result: &Result<Items, String>) -> bool {
    let Some(Dialog::Pick(picker)) = &mut state.dialog else {
        return false;
    };
    if picker.songs_from == Some(generation) {
        picker.songs_from = None;
        picker.songs = match result {
            Ok(Items::Songs(songs)) => Load::Ready(ids(songs)),
            Ok(_) => Load::Ready(Vec::new()),
            Err(why) => Load::Failed(why.clone()),
        };
        return true;
    }
    if picker.lists_from != generation {
        return false;
    }
    match result {
        Ok(Items::Playlists(all)) => {
            let editable = all.iter().filter(|p| !p.read_only).cloned().collect();
            picker.lists = Load::Ready(editable);
            state.playlists.clone_from(all);
            sync_lists(state);
        }
        Ok(_) => {}
        Err(why) => {
            picker.lists = Load::Failed(why.clone());
            toast(state, why.clone());
        }
    }
    true
}

/// Shows the lists as now known on the pages that list them.
fn sync_lists(state: &mut State) {
    for page in state.stacks.iter_mut().flatten() {
        if let Load::Ready(Items::Playlists(lists)) = &mut page.content {
            lists.clone_from(&state.playlists);
            page.cursor = page.cursor.min(lists.len().saturating_sub(1));
        }
    }
}

/// Puts on screen what the server was just read to hold.
fn show(state: &mut State, list: Playlist, songs: Vec<Song>, moved: Option<(usize, usize)>) {
    let mut items = Items::Songs(songs);
    marks::patch(state, &mut items);
    // A reply asked for earlier must not bring the old content back.
    state.last_generation += 1;
    let generation = state.last_generation;
    for page in state.stacks.iter_mut().flatten() {
        if matches!(&page.request, Request::PlaylistSongs(id) if *id == list.id) {
            let last = items.len().saturating_sub(1);
            if let Some((from, to)) = moved
                && page.cursor == from
            {
                page.cursor = to;
            }
            page.cursor = page.cursor.min(last);
            page.generation = generation;
            page.title.clone_from(&list.name);
            page.content = Load::Ready(items.clone());
        }
    }
    match state.playlists.iter_mut().find(|p| p.id == list.id) {
        Some(known) => *known = list,
        None => state.playlists.push(list),
    }
    sync_lists(state);
}

/// Drops a list that is gone.
fn forget(state: &mut State, id: &PlaylistId) {
    state.playlists.retain(|p| p.id != *id);
    for stack in &mut state.stacks {
        let open = stack
            .iter()
            .position(|p| matches!(&p.request, Request::PlaylistSongs(of) if of == id));
        if let Some(i) = open {
            stack.truncate(i.max(1));
        }
    }
    sync_lists(state);
}

/// Asks again for what may be stale.
fn reread(state: &mut State, id: Option<&PlaylistId>, fx: &mut Vec<Effect>) {
    let mut next = state.last_generation;
    for page in state.stacks.iter_mut().flatten() {
        let stale = match &page.request {
            Request::Playlists => true,
            Request::PlaylistSongs(of) => Some(of) == id,
            _ => false,
        };
        if stale {
            next += 1;
            page.generation = next;
            page.content = Load::Loading;
            fx.push(Effect::Fetch(next, page.request.clone()));
        }
    }
    state.last_generation = next;
}

/// Takes the server's answer to a write.
pub(crate) fn done(
    state: &mut State,
    job: PlaylistJob,
    result: Result<PlaylistReport, SourceError>,
    fx: &mut Vec<Effect>,
) {
    let key = job_key(&job);
    state.playlist_writes.remove(&key);
    let report = match result {
        Ok(report) => report,
        Err(error) => {
            let name = match &job {
                PlaylistJob::Create { name, .. } | PlaylistJob::Edit { name, .. } => name,
            };
            let why = error.message(state.lang);
            toast(state, playlist_failed(state.lang, name, &why));
            if matches!(error, SourceError::NotFound) {
                reread(state, key.as_ref(), fx);
            }
            return;
        }
    };
    let text = playlist_outcome(state.lang, &job, &report.result);
    toast(state, text);
    let moved = match (&job, &report.result) {
        (
            PlaylistJob::Edit {
                edit: PlaylistEdit::Move { from, to, .. },
                ..
            },
            PlaylistResult::Done,
        ) => Some((*from, *to)),
        _ => None,
    };
    match report.now {
        PlaylistNow::Holds { playlist, songs } => show(state, playlist, songs, moved),
        PlaylistNow::Gone => {
            if let Some(id) = &key {
                forget(state, id);
            }
        }
        // Nothing was sent: what is on screen still holds.
        PlaylistNow::Unknown if matches!(report.result, PlaylistResult::TooLong) => {}
        PlaylistNow::Unknown => reread(state, key.as_ref(), fx),
    }
}
