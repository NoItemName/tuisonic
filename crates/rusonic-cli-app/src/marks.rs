//! Favorites and ratings: shown at once, then written to the server.
//!
//! Only one request per item and kind is on its way. What is asked meanwhile
//! is sent when it is answered, so the last press is what the server keeps.

use std::collections::HashMap;
use std::mem::{Discriminant, discriminant};

use rusonic_cli_domain::{Change, Mark, SourceError, Target, Text, mark_failed};

use crate::update::toast;
use crate::{Effect, Items, Library, Load, State, Subject};

/// A mark not yet settled with the server.
#[derive(Debug)]
pub(crate) struct Write {
    /// What the server is known to hold.
    confirmed: Change,
    /// What was sent and is unanswered.
    sent: Change,
    /// What the user last asked for.
    wanted: Change,
    /// Name of the item, for the message of a failure.
    name: String,
}

/// The writes by item and kind of change.
pub(crate) type Writes = HashMap<(Target, Discriminant<Change>), Write>;

/// The change that leaves `mark` as it is, of the same kind as `like`.
fn current(mark: Mark, like: Change) -> Change {
    match like {
        Change::Star(_) => Change::Star(mark.starred),
        Change::Rate(_) => Change::Rate(mark.rating.unwrap_or(0)),
    }
}

/// Says, the first time only, that there are no favorites here.
pub(crate) fn tell_unsupported(state: &mut State) {
    if !state.told_no_favorites {
        state.told_no_favorites = true;
        toast(state, Text::NoFavoritesSupport.get(state.lang));
    }
}

/// Sets `change` on the item: on screen now, on the server as soon as it can.
pub(crate) fn request(state: &mut State, subject: &Subject, change: Change, fx: &mut Vec<Effect>) {
    let Some(target) = subject.target() else {
        return;
    };
    if matches!(change, Change::Star(_)) && state.no_favorites {
        return tell_unsupported(state);
    }
    if matches!(change, Change::Rate(_)) && !target.rateable() {
        return;
    }
    let key = (target.clone(), discriminant(&change));
    if let Some(write) = state.writes.get_mut(&key) {
        write.wanted = change;
    } else {
        let confirmed = current(subject.mark(), change);
        // Airsonic keeps the rating of some folders without telling it: there may
        // be one to remove.
        if confirmed == change && change != Change::Rate(0) {
            return;
        }
        let write = Write {
            confirmed,
            sent: change,
            wanted: change,
            name: subject.name().to_owned(),
        };
        state.writes.insert(key, write);
        fx.push(Effect::Write(target.clone(), change));
    }
    apply(state, &target, change);
}

/// Takes the server's answer: sends what was asked meanwhile, or undoes.
pub(crate) fn written(
    state: &mut State,
    target: Target,
    change: Change,
    result: Result<(), SourceError>,
    fx: &mut Vec<Effect>,
) {
    let key = (target.clone(), discriminant(&change));
    let Some(write) = state.writes.get_mut(&key) else {
        return;
    };
    match result {
        Ok(()) => {
            write.confirmed = write.sent;
            if write.wanted == write.sent {
                state.writes.remove(&key);
            } else {
                write.sent = write.wanted;
                fx.push(Effect::Write(target, write.sent));
            }
        }
        Err(error) => {
            let Some(write) = state.writes.remove(&key) else {
                return;
            };
            apply(state, &target, write.confirmed);
            if matches!(error, SourceError::Unsupported) && matches!(change, Change::Star(_)) {
                state.no_favorites = true;
                return tell_unsupported(state);
            }
            let why = error.message(state.lang);
            toast(state, mark_failed(state.lang, &write.name, &why));
        }
    }
}

/// Changes the mark of every copy of the item.
fn apply(state: &mut State, target: &Target, change: Change) {
    let mut set = |found: &Target, mark: &mut Mark| {
        if found == target {
            mark.apply(change);
        }
    };
    for page in state.stacks.iter_mut().flatten() {
        if let Load::Ready(items) = &mut page.content {
            items.each_mark(&mut set);
        }
    }
    if let Target::Song(id) = target {
        state.queue.mark(id, change);
    }
    if let Some(search) = &mut state.remote_search
        && let Load::Ready(found) = &mut search.results
    {
        for song in &mut found.songs {
            set(&Target::Song(song.id.clone()), &mut song.mark);
        }
        for album in &mut found.albums {
            set(&Target::Album(album.id.clone()), &mut album.mark);
        }
    }
    if let Some(menu) = &mut state.menu {
        menu.subject.each_mark(&mut set);
    }
}

/// A reply may have left the server before a write reached it.
pub(crate) fn patch(state: &State, items: &mut Items) {
    if state.writes.is_empty() {
        return;
    }
    items.each_mark(&mut |target, mark| {
        for ((of, _), write) in &state.writes {
            if of == target {
                mark.apply(write.wanted);
            }
        }
    });
}

impl Items {
    /// Calls `f` with every item that has a mark.
    pub(crate) fn each_mark(&mut self, f: &mut impl FnMut(&Target, &mut Mark)) {
        let (mut folders, mut artists, mut albums, mut songs): (
            &mut [_],
            &mut [_],
            &mut [_],
            &mut [_],
        ) = (&mut [], &mut [], &mut [], &mut []);
        match self {
            Self::Artists(v) => artists = v,
            Self::Albums(v) => albums = v,
            Self::Songs(v) => songs = v,
            Self::Directory(d)
            | Self::Library(Library {
                contents: Load::Ready(d),
                ..
            }) => (folders, songs) = (&mut d.folders, &mut d.songs),
            Self::Search(r) => {
                (artists, albums, songs) = (&mut r.artists, &mut r.albums, &mut r.songs);
            }
            Self::Favorites(s) => {
                folders = &mut s.folders;
                let r = &mut s.found;
                (artists, albums, songs) = (&mut r.artists, &mut r.albums, &mut r.songs);
            }
            Self::Playlists(_)
            | Self::MusicFolders(_)
            | Self::Library(_)
            | Self::Scan(_)
            | Self::Lyrics(_) => {}
        }
        for d in folders {
            f(&Target::Folder(d.id.clone()), &mut d.mark);
        }
        for a in artists {
            f(&Target::Artist(a.id.clone()), &mut a.mark);
        }
        for a in albums {
            f(&Target::Album(a.id.clone()), &mut a.mark);
        }
        for s in songs {
            f(&Target::Song(s.id.clone()), &mut s.mark);
        }
    }
}
