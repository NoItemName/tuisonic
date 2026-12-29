//! What can be done with one row, from the context menu or a key.
//!
//! The menu keeps a copy of the row it was opened on, so a list that changes
//! under it cannot make it act on another one.

use acli_domain::{
    Album, Artist, Change, Folder, MAX_RATING, Mark, MusicFolder, Playlist, Song, Target, Text,
};

use crate::update::{add, fetch, open, play_index, remove_at, toast};
use crate::{Action, Effect, Focus, Load, Request, Row, Section, State, Within, marks, playlists};

/// The row being acted on.
#[derive(Clone, Debug)]
pub enum Subject {
    /// A song.
    Song {
        /// The song.
        song: Box<Song>,
        /// Its token, for an entry of the queue.
        queued: Option<u64>,
        /// The songs listed with it, which playing it queues.
        list: Vec<Song>,
        /// Its place among them.
        index: usize,
    },
    /// An album.
    Album(Album),
    /// An artist.
    Artist(Artist),
    /// A playlist.
    Playlist(Playlist),
    /// A directory.
    Folder(Folder),
    /// A library root.
    MusicFolder(MusicFolder),
}

/// Something the menu offers. Which ones depends on the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Play it now.
    Play,
    /// Add to the queue.
    Append,
    /// Queue after the current track.
    PlayNext,
    /// Open its contents.
    Open,
    /// Open its artist.
    GoArtist,
    /// Open its album.
    GoAlbum,
    /// Star or unstar.
    Favorite,
    /// Choose a rating.
    Rate,
    /// Remove from the queue.
    Remove,
    /// Add its songs to a playlist.
    AddToList,
    /// Add the whole queue to a playlist.
    AddQueueToList,
    /// Rename the playlist.
    RenameList,
    /// Delete the playlist.
    DeleteList,
    /// Move the entry up in the open playlist.
    MoveUp,
    /// Move it down.
    MoveDown,
    /// Take it out of the playlist.
    RemoveFromList,
}

/// One row of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    /// A command.
    Command(Command),
    /// A rating from 0, which removes it, to [`MAX_RATING`].
    Stars(u8),
}

/// The open menu.
#[derive(Debug)]
pub struct Menu {
    /// What it acts on.
    pub subject: Subject,
    /// Highlighted entry.
    pub cursor: usize,
    /// It is showing the ratings.
    pub rating: bool,
    /// Opened straight on the ratings, so there is nothing to go back to.
    direct: bool,
    /// The entry of an open playlist the menu is on.
    within: Option<Within>,
}

impl Subject {
    /// Its name.
    pub fn name(&self) -> &str {
        match self {
            Self::Song { song, .. } => &song.title,
            Self::Album(a) => &a.name,
            Self::Artist(a) => &a.name,
            Self::Playlist(p) => &p.name,
            Self::Folder(f) => &f.name,
            Self::MusicFolder(m) => &m.name,
        }
    }

    /// What can be starred or rated, if anything.
    pub fn target(&self) -> Option<Target> {
        Some(match self {
            Self::Song { song, .. } => Target::Song(song.id.clone()),
            Self::Album(a) => Target::Album(a.id.clone()),
            Self::Artist(a) => Target::Artist(a.id.clone()),
            Self::Folder(f) => Target::Folder(f.id.clone()),
            Self::Playlist(_) | Self::MusicFolder(_) => return None,
        })
    }

    /// Its favorite and rating.
    pub fn mark(&self) -> Mark {
        match self {
            Self::Song { song, .. } => song.mark,
            Self::Album(a) => a.mark,
            Self::Artist(a) => a.mark,
            Self::Folder(f) => f.mark,
            Self::Playlist(_) | Self::MusicFolder(_) => Mark::default(),
        }
    }

    pub(crate) fn each_mark(&mut self, f: &mut impl FnMut(&Target, &mut Mark)) {
        let Some(target) = self.target() else { return };
        match self {
            Self::Song { song, list, .. } => {
                f(&target, &mut song.mark);
                for other in list {
                    f(&Target::Song(other.id.clone()), &mut other.mark);
                }
            }
            Self::Album(a) => f(&target, &mut a.mark),
            Self::Artist(a) => f(&target, &mut a.mark),
            Self::Folder(d) => f(&target, &mut d.mark),
            Self::Playlist(_) | Self::MusicFolder(_) => {}
        }
    }

    /// The commands for this kind of row, in the order shown.
    pub fn commands(&self, favorites: bool) -> Vec<Command> {
        use Command::*;
        let mut found = match self {
            Self::Song { queued: None, .. } => vec![Play, Append, PlayNext],
            Self::Song { .. } => vec![Play],
            Self::Album(_) | Self::Playlist(_) | Self::Folder(_) => {
                vec![Play, Append, PlayNext, Open]
            }
            Self::Artist(_) | Self::MusicFolder(_) => vec![Open],
        };
        match self {
            Self::Song { song, .. } => {
                found.extend(song.artist_id.is_some().then_some(GoArtist));
                found.extend(song.album_id.is_some().then_some(GoAlbum));
            }
            Self::Album(a) => found.extend(a.artist_id.is_some().then_some(GoArtist)),
            _ => {}
        }
        if let Some(target) = self.target() {
            found.extend(favorites.then_some(Favorite));
            found.extend(target.rateable().then_some(Rate));
        }
        match self {
            Self::Song { queued: None, .. } | Self::Album(_) | Self::Folder(_) => {
                found.push(AddToList);
            }
            Self::Song { .. } => found.extend([AddToList, AddQueueToList]),
            Self::Playlist(p) if !p.read_only => found.extend([RenameList, DeleteList]),
            _ => {}
        }
        if matches!(
            self,
            Self::Song {
                queued: Some(_),
                ..
            }
        ) {
            found.push(Remove);
        }
        found
    }
}

impl Menu {
    /// Its rows now.
    pub fn entries(&self, favorites: bool) -> Vec<MenuEntry> {
        if self.rating {
            (0..=MAX_RATING).rev().map(MenuEntry::Stars).collect()
        } else {
            let mut commands = self.subject.commands(favorites);
            if let Some(within) = &self.within {
                commands.extend((within.index > 0).then_some(Command::MoveUp));
                let below = within.index + 1 < within.seen.len();
                commands.extend(below.then_some(Command::MoveDown));
                commands.push(Command::RemoveFromList);
            }
            commands.into_iter().map(MenuEntry::Command).collect()
        }
    }

    /// Shows the ratings, with the one the item has highlighted.
    fn ratings(&mut self) {
        self.rating = true;
        let has = self.subject.mark().rating.unwrap_or(0);
        self.cursor = usize::from(MAX_RATING - has);
    }
}

fn song(song: &Song, queued: Option<u64>, list: &[Song], index: usize) -> Subject {
    Subject::Song {
        song: Box::new(song.clone()),
        queued,
        list: list.to_vec(),
        index,
    }
}

fn queued(state: &State, index: usize) -> Option<Subject> {
    let entry = state.queue.entries.get(index)?;
    Some(song(&entry.song, Some(entry.token), &[], 0))
}

impl State {
    /// The row a key acts on: the current song when the cursor is on what is
    /// playing, the one under the cursor otherwise.
    pub fn subject(&self) -> Option<Subject> {
        if self.full || self.focus == Focus::Now {
            return queued(self, self.queue.current?);
        }
        if self.focus == Focus::Sidebar {
            return None;
        }
        if self.section == Section::Queue {
            return queued(self, self.queue_cursor);
        }
        let page = self.page()?;
        let Load::Ready(items) = &page.content else {
            return None;
        };
        Some(match items.row(page.cursor)? {
            Row::Header(_) => return None,
            Row::Artist(a) => Subject::Artist(a.clone()),
            Row::Album(a) => Subject::Album(a.clone()),
            Row::Playlist(p) => Subject::Playlist(p.clone()),
            Row::MusicFolder(m) => Subject::MusicFolder(m.clone()),
            Row::Folder(f) => Subject::Folder(f.clone()),
            Row::Song(found) => {
                let (list, index) = items.songs_from(page.cursor)?;
                song(found, None, list, index)
            }
        })
    }
}

/// Opens the menu on the row under the cursor, on its ratings if asked to.
pub(crate) fn show(state: &mut State, rating: bool) {
    let Some(subject) = state.subject() else {
        return;
    };
    let rateable = subject.target().is_some_and(|t| t.rateable());
    if rating && !rateable || subject.commands(!state.no_favorites).is_empty() {
        return;
    }
    state.typing = false;
    let within = match &subject {
        Subject::Song { queued: None, .. } => state.within(),
        _ => None,
    };
    let mut menu = Menu {
        subject,
        cursor: 0,
        rating: false,
        direct: rating,
        within,
    };
    if rating {
        menu.ratings();
    }
    state.menu = Some(menu);
}

/// Stars or unstars the subject.
pub(crate) fn toggle_favorite(state: &mut State, subject: &Subject, fx: &mut Vec<Effect>) {
    let on = !subject.mark().starred;
    marks::request(state, subject, Change::Star(on), fx);
}

/// Does `command` with what the menu was opened on.
fn run(state: &mut State, menu: Menu, command: Command, fx: &mut Vec<Effect>) {
    let Menu {
        subject, within, ..
    } = menu;
    // What holds songs is asked for them first.
    let songs = match &subject {
        Subject::Album(a) => Some(Request::AlbumSongs(a.id.clone())),
        Subject::Playlist(p) => Some(Request::PlaylistSongs(p.id.clone())),
        Subject::Folder(f) => Some(Request::FolderSongs(f.id.clone())),
        _ => None,
    };
    let artist = match &subject {
        Subject::Song { song, .. } => song.artist_id.clone().map(|id| (id, song.artist.clone())),
        Subject::Album(a) => a.artist_id.clone().map(|id| (id, a.artist.clone())),
        _ => None,
    };
    if command == Command::Play {
        // An album asked for earlier must not replace this later.
        state.album_play = None;
    }
    match command {
        Command::Play => match &subject {
            Subject::Song {
                queued: Some(token),
                ..
            } => match state.queue.index_of(*token) {
                Some(i) => {
                    state.menu_play = None;
                    state.queue_cursor = i;
                    play_index(state, i, fx);
                }
                None => toast(state, Text::NotInQueue.get(state.lang)),
            },
            Subject::Song { list, index, .. } => {
                state.menu_play = None;
                state.queue.replace(list.clone(), *index);
                state.queue_cursor = *index;
                play_index(state, *index, fx);
            }
            _ => {
                if let Some(request) = songs {
                    state.menu_play = Some(fetch(state, request, fx));
                }
            }
        },
        Command::Append | Command::PlayNext => {
            let next = command == Command::PlayNext;
            if let Subject::Song { song, .. } = subject {
                add(state, vec![*song], next, fx);
            } else if let Some(request) = songs {
                let generation = fetch(state, request, fx);
                state.pending_adds.insert(generation, next);
            }
        }
        Command::Open => {
            let request = match &subject {
                Subject::Artist(a) => Request::ArtistAlbums(a.id.clone()),
                Subject::MusicFolder(m) => Request::FolderIndex(m.id.clone()),
                Subject::Folder(f) => Request::Directory(f.id.clone()),
                _ => match songs {
                    Some(request) => request,
                    None => return,
                },
            };
            open(state, subject.name().to_owned(), request, fx);
        }
        Command::GoArtist => {
            if let Some((id, name)) = artist {
                let title = name.unwrap_or_else(|| Text::Artists.get(state.lang).into());
                open(state, title, Request::ArtistAlbums(id), fx);
            }
        }
        Command::GoAlbum => {
            if let Subject::Song { song, .. } = subject
                && let Some(id) = song.album_id
            {
                let title = song
                    .album
                    .unwrap_or_else(|| Text::Albums.get(state.lang).into());
                open(state, title, Request::AlbumSongs(id), fx);
            }
        }
        Command::Favorite => toggle_favorite(state, &subject, fx),
        Command::Rate => {}
        Command::AddToList => playlists::add_subject(state, &subject, fx),
        Command::AddQueueToList => playlists::add_queue(state, fx),
        Command::RenameList | Command::DeleteList => {
            if let Subject::Playlist(list) = &subject {
                if command == Command::RenameList {
                    playlists::rename(state, list);
                } else {
                    playlists::delete(state, list);
                }
            }
        }
        Command::MoveUp | Command::MoveDown | Command::RemoveFromList => {
            if let Some(within) = within {
                match command {
                    Command::MoveUp => playlists::shift(state, within, false, fx),
                    Command::MoveDown => playlists::shift(state, within, true, fx),
                    _ => playlists::remove(state, within, fx),
                }
            }
        }
        Command::Remove => {
            let Subject::Song {
                queued: Some(token),
                ..
            } = subject
            else {
                return;
            };
            match state.queue.index_of(token) {
                Some(i) => remove_at(state, i, fx),
                None => toast(state, Text::NotInQueue.get(state.lang)),
            }
        }
    }
}

/// Runs the entry at `index`.
fn choose(state: &mut State, index: usize, fx: &mut Vec<Effect>) {
    let favorites = !state.no_favorites;
    let Some(menu) = &mut state.menu else { return };
    let Some(entry) = menu.entries(favorites).get(index).copied() else {
        return;
    };
    if entry == MenuEntry::Command(Command::Rate) {
        return menu.ratings();
    }
    let Some(menu) = state.menu.take() else {
        return;
    };
    match entry {
        MenuEntry::Command(command) => run(state, menu, command, fx),
        MenuEntry::Stars(n) => marks::request(state, &menu.subject, Change::Rate(n), fx),
    }
}

/// Handles what belongs to the open menu; returns whether it did.
pub(crate) fn in_menu(state: &mut State, action: Action, fx: &mut Vec<Effect>) -> bool {
    let favorites = !state.no_favorites;
    let Some(menu) = &mut state.menu else {
        return false;
    };
    let entries = menu.entries(favorites);
    let last = entries.len().saturating_sub(1) as isize;
    let to = |i: isize| i.clamp(0, last) as usize;
    let at = menu.cursor as isize;
    let command = match action {
        Action::Append => Command::Append,
        Action::PlayNext => Command::PlayNext,
        Action::Remove => Command::Remove,
        Action::ToggleFavorite => Command::Favorite,
        Action::Rate => Command::Rate,
        Action::AddToPlaylist => Command::AddToList,
        Action::AddQueueToPlaylist => Command::AddQueueToList,
        Action::RenamePlaylist => Command::RenameList,
        Action::DeletePlaylist => Command::DeleteList,
        Action::MoveUp => Command::MoveUp,
        Action::MoveDown => Command::MoveDown,
        Action::RemoveFromPlaylist => Command::RemoveFromList,
        _ => {
            match action {
                Action::Up => menu.cursor = to(at - 1),
                Action::Down => menu.cursor = to(at + 1),
                Action::PageUp | Action::Top => menu.cursor = 0,
                Action::PageDown | Action::Bottom => menu.cursor = to(isize::MAX),
                Action::Scroll(_, delta) => menu.cursor = to(at.saturating_add(delta)),
                Action::Enter => {
                    let cursor = menu.cursor;
                    choose(state, cursor, fx);
                }
                Action::MenuChoose(i) => choose(state, i, fx),
                Action::Back if menu.rating && !menu.direct => {
                    menu.rating = false;
                    let rate = MenuEntry::Command(Command::Rate);
                    let entries = menu.entries(favorites);
                    menu.cursor = entries.iter().position(|e| *e == rate).unwrap_or(0);
                }
                Action::Back | Action::ContextMenu | Action::MenuClose => state.menu = None,
                // These would act on what the menu covers.
                Action::FocusNext
                | Action::FocusPrev
                | Action::Focus(_)
                | Action::Select(..)
                | Action::Crumb(_)
                | Action::SetRating(_) => {}
                // Anything that changes the view closes the menu first.
                Action::Search
                | Action::Help
                | Action::FullScreen
                | Action::Ambient
                | Action::Gallery
                | Action::OpenSettings
                | Action::CommandPalette
                | Action::ScanLibrary
                | Action::NewPlaylist
                | Action::ToggleBrowse
                | Action::Lyrics
                | Action::Go(_) => {
                    state.menu = None;
                    return false;
                }
                _ => return false,
            }
            return true;
        }
    };
    // The keys of the commands act on the row of the menu, not on the cursor.
    let wanted = MenuEntry::Command(command);
    if let Some(i) = menu.entries(favorites).iter().position(|e| *e == wanted) {
        choose(state, i, fx);
    }
    true
}
