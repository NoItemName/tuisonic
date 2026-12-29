use std::time::Duration;

use acli_domain::{
    Browse, Change, Directory, PlayState, PlayerEvent, Text, playback_failed, queued, search_title,
};

use crate::{
    ALBUM_PAGE, Action, Effect, Focus, Gallery, Items, Library, Load, Motion, Msg, Page,
    RemoteSearch, Repeat, Request, Row, Scan, Section, Setting, State, Subject, Switch, Toast,
    Vacancy, Viz, listen, lyrics, marks, menu, playlists, scan,
};

const SEEK_STEP: Duration = Duration::from_secs(10);
/// Failures in a row before playback gives up.
const PATIENCE: u8 = 3;
/// Seeking stops this far from the end: reaching it would start the next song,
/// even when paused, and a held key would run through the queue.
const SEEK_MARGIN: Duration = Duration::from_secs(1);

/// Applies a message to the state and returns the work to do.
pub fn update(state: &mut State, msg: Msg) -> Vec<Effect> {
    let mut fx = Vec::new();
    match msg {
        Msg::Init => go(state, state.section, &mut fx),
        Msg::Action(a) => action(state, a, &mut fx),
        Msg::Player(e) => player(state, e, &mut fx),
        Msg::Status(mut s) => {
            // A restored queue shows as paused while the player has nothing.
            state.held = state.held.filter(|(token, _)| {
                s.state == PlayState::Stopped
                    && state.queue.current_entry().map(|e| e.token) == Some(*token)
            });
            if let Some((token, position)) = state.held {
                s.state = PlayState::Paused;
                s.token = Some(token);
                s.position = position;
            }
            // Fall back to the library duration when the decoder reports none.
            s.duration = s
                .duration
                .or_else(|| state.queue.current_entry()?.song.duration);
            state.status = s;
        }
        Msg::Loaded(generation, result) => loaded(state, generation, result, &mut fx),
        Msg::Notice(text) => toast(state, text),
        Msg::Written(target, change, result) => {
            marks::written(state, target, change, result, &mut fx);
        }
        Msg::PlaylistDone(job, result) => playlists::done(state, job, result, &mut fx),
        Msg::Tick(dt) => {
            listen::tick(state, dt, &mut fx);
            for t in &mut state.toasts {
                t.left = t.left.saturating_sub(dt);
            }
            state.toasts.retain(|t| !t.left.is_zero());
            scan::tick(state, dt, &mut fx);
            if let Some(left) = state.search_due {
                state.search_due = Some(left.saturating_sub(dt));
                if left <= dt {
                    run_search(state, &mut fx);
                }
            }
        }
    }
    scan::check_folders(state, &mut fx);
    load_more(state, &mut fx);
    lyrics::sync(state, &mut fx);
    fx
}

pub(crate) fn toast(state: &mut State, text: impl Into<String>) {
    state.toasts.push(Toast {
        text: text.into(),
        left: Duration::from_secs(4),
    });
    if state.toasts.len() > 3 {
        state.toasts.remove(0);
    }
}

pub(crate) fn fetch(state: &mut State, request: Request, fx: &mut Vec<Effect>) -> u64 {
    state.last_generation += 1;
    fx.push(Effect::Fetch(state.last_generation, request));
    state.last_generation
}

fn page(state: &mut State, title: String, request: Request, fx: &mut Vec<Effect>) -> Page {
    let generation = fetch(state, request.clone(), fx);
    Page {
        title,
        request,
        generation,
        content: Load::Loading,
        cursor: 0,
        scroll: 0,
        more: false,
        loading_more: false,
    }
}

fn go(state: &mut State, section: Section, fx: &mut Vec<Effect>) {
    let again = state.section == section;
    state.section = section;
    let request = match section {
        Section::Artists => match state.browse {
            Browse::Tags => Request::Artists,
            Browse::Folders => Request::MusicFolders,
        },
        Section::Albums => Request::Albums { offset: 0 },
        Section::Random => Request::Random,
        Section::Playlists => Request::Playlists,
        Section::Queue => return,
        Section::Favorites => Request::Favorites,
    };
    if section == Section::Favorites && state.no_favorites {
        // Nothing to ask for: an empty page, and the view says why.
        state.stacks[section.index()] = vec![Page {
            title: state.section_title(section).into(),
            request,
            generation: 0,
            content: Load::Ready(Items::Favorites(Default::default())),
            cursor: 0,
            scroll: 0,
            more: false,
            loading_more: false,
        }];
        return;
    }
    let stack = &state.stacks[section.index()];
    // Favorites and playlists change from anywhere, even other clients: their
    // top is always read again.
    let reload = stack.is_empty()
        || (matches!(section, Section::Favorites | Section::Playlists) && stack.len() == 1)
        || (again && section == Section::Random)
        || matches!(
            stack.first().map(|p| &p.content),
            Some(
                Load::Failed(_)
                    | Load::Ready(Items::Library(Library {
                        contents: Load::Failed(_),
                        ..
                    }))
            )
        );
    if reload {
        let mut root = page(state, state.section_title(section).into(), request, fx);
        // The roots are read again, but the known switches stay on screen.
        if root.request == Request::MusicFolders
            && let Some(switches) = switches(state)
        {
            // Past the switches: on the first row of what comes.
            root.cursor = switches.len();
            root.content = Load::Ready(Items::Library(Library {
                switches,
                contents: Load::Loading,
            }));
        }
        state.stacks[section.index()] = vec![root];
    } else if again {
        state.stacks[section.index()].truncate(1);
    }
}

/// Shortest text worth searching.
const SEARCH_MIN: usize = 2;
const SEARCH_DELAY: Duration = Duration::from_millis(250);

fn searching(page: &Page) -> bool {
    matches!(page.request, Request::Search(_))
}

/// Removes the results, going back to what was there before.
fn drop_search(state: &mut State) {
    for stack in &mut state.stacks {
        if let Some(i) = stack.iter().position(searching) {
            stack.truncate(i);
        }
    }
    if let Some(section) = state.search_from.take() {
        state.section = section;
    }
}

/// Searches what is in the box. Replacing the page drops late replies.
fn run_search(state: &mut State, fx: &mut Vec<Effect>) {
    state.search_due = None;
    let query = state.query.trim().to_string();
    if query.chars().count() < SEARCH_MIN {
        return drop_search(state);
    }
    if state.section == Section::Queue {
        state.search_from = Some(Section::Queue);
        go(state, Section::Artists, fx);
    }
    let title = search_title(state.lang, &query);
    let next = page(state, title, Request::Search(query), fx);
    let stack = &mut state.stacks[state.section.index()];
    if let Some(i) = stack.iter().position(searching) {
        stack.truncate(i);
    }
    stack.push(next);
}

/// Changes section, forgetting the search.
fn switch(state: &mut State, section: Section, fx: &mut Vec<Effect>) {
    state.search_from = None;
    state.search_due = None;
    state.query.clear();
    state.typing = false;
    drop_search(state);
    go(state, section, fx);
}

fn loaded(state: &mut State, generation: u64, result: Result<Items, String>, fx: &mut Vec<Effect>) {
    if scan::loaded(state, generation, &result, fx) || lyrics::loaded(state, generation, &result) {
        return;
    }
    let mut result = result;
    if let Ok(items) = &mut result {
        marks::patch(state, items);
    }
    if playlists::loaded(state, generation, &result) {
        return;
    }
    if let Ok(Items::Playlists(all)) = &result {
        state.playlists.clone_from(all);
    }
    if state.menu_play == Some(generation) {
        state.menu_play = None;
        match result {
            Ok(Items::Songs(songs)) if !songs.is_empty() => {
                state.queue.replace(songs, 0);
                state.queue_cursor = 0;
                play_index(state, 0, fx);
            }
            Ok(_) => toast(state, Text::EmptyAlbum.get(state.lang)),
            Err(e) => toast(state, e),
        }
        return;
    }
    if let Some(next) = state.pending_adds.remove(&generation) {
        match result {
            Ok(Items::Songs(songs)) => add(state, songs, next, fx),
            Ok(_) => {}
            Err(e) => toast(state, e),
        }
        return;
    }
    if let Some((wanted, progress)) = &mut state.album_play
        && *wanted == generation
    {
        let songs = match result {
            Ok(Items::Songs(songs)) if !songs.is_empty() => songs,
            Ok(_) => {
                *progress = Load::Failed(Text::EmptyAlbum.get(state.lang).into());
                return;
            }
            Err(e) => {
                *progress = Load::Failed(e);
                return;
            }
        };
        *progress = Load::Ready(());
        state.queue.replace(songs, 0);
        state.queue_cursor = 0;
        return play_index(state, 0, fx);
    }
    if let Some(search) = &mut state.remote_search
        && search.generation == generation
    {
        search.results = match &result {
            Ok(Items::Search(found)) => Load::Ready(found.clone()),
            Ok(_) => Load::Ready(Default::default()),
            Err(e) => Load::Failed(e.clone()),
        };
    }
    if state.folders_fetch == Some(generation) {
        state.folders_fetch = None;
    }
    // Kept for the settings panel and for the switches of the folders.
    if let Ok(Items::MusicFolders(roots)) = &result {
        state.music_folders.clone_from(roots);
        return show_roots(state, generation, fx);
    }
    let Some(page) = state
        .stacks
        .iter_mut()
        .flatten()
        .find(|p| p.generation == generation)
    else {
        return;
    };
    let paged = matches!(page.request, Request::Albums { .. });
    match result {
        Ok(items) => {
            if let Items::Albums(new) = &items {
                page.more = paged && new.len() as u32 >= ALBUM_PAGE;
            }
            match (&mut page.content, items) {
                (Load::Ready(Items::Albums(old)), Items::Albums(new)) if page.loading_more => {
                    old.extend(new);
                }
                (Load::Ready(Items::Library(library)), Items::Directory(found)) => {
                    library.contents = Load::Ready(found);
                    // With nothing under them, the first switch.
                    if page.cursor >= library.len() {
                        page.cursor = 0;
                    }
                    // A group header is not selectable: move past it.
                    if matches!(library.row(page.cursor), Some(Row::Group(_))) {
                        page.cursor += 1;
                    }
                }
                (content, items) => {
                    // Start on the first selectable row.
                    page.cursor = usize::from(
                        matches!(items, Items::Search(_) | Items::Favorites(_))
                            || matches!(items.row(0), Some(Row::Group(_))),
                    );
                    *content = Load::Ready(items);
                }
            }
            page.loading_more = false;
        }
        Err(e) if page.loading_more => {
            page.loading_more = false;
            page.more = false;
            toast(state, e);
        }
        Err(e) => match &mut page.content {
            // The switches stay: one of them may be what fails.
            Load::Ready(Items::Library(library)) => library.contents = Load::Failed(e),
            content => *content = Load::Failed(e),
        },
    }
}

/// A switch for each root, unless there is nothing to switch: a lone root is
/// only listed while it is hidden.
fn switches(state: &State) -> Option<Vec<Switch>> {
    let switches: Vec<_> = state
        .music_folders
        .iter()
        .map(|root| Switch {
            shown: !state.hidden_folders.contains(root.id.as_str()),
            root: root.clone(),
        })
        .collect();
    (switches.len() > 1 || switches.iter().any(|s| !s.shown)).then_some(switches)
}

/// Turns the page waiting for the roots into the top of the folders: the
/// switches, and under them what the shown roots hold. A lone music folder is
/// not worth a switch: the page shows its index instead.
fn show_roots(state: &mut State, generation: u64, fx: &mut Vec<Effect>) {
    let switches = switches(state);
    let lone = state.music_folders.first().map(|r| r.id.clone());
    let next = state.last_generation + 1;
    let Some(page) = state
        .stacks
        .iter_mut()
        .flatten()
        .find(|p| p.generation == generation)
    else {
        return;
    };
    let request = match switches {
        None => {
            page.cursor = 0;
            page.content = Load::Loading;
            match lone {
                Some(root) => Request::FolderIndex(root),
                None => {
                    page.content = Load::Ready(Items::Directory(Directory::default()));
                    return;
                }
            }
        }
        Some(switches) => {
            // The cursor stays on its switch; otherwise it waits past them.
            let on_switch = matches!(
                &page.content,
                Load::Ready(Items::Library(old)) if page.cursor < old.switches.len()
            ) && page.cursor < switches.len();
            if !on_switch {
                page.cursor = switches.len();
            }
            let (shown, hidden): (Vec<_>, Vec<_>) = switches.iter().partition(|s| s.shown);
            let ids = |of: Vec<&Switch>| of.iter().map(|s| s.root.id.clone()).collect();
            let (shown, hidden): (Vec<_>, Vec<_>) = (ids(shown), ids(hidden));
            // Asking for no root would bring everything.
            let none = shown.is_empty();
            if none && !on_switch {
                page.cursor = 0;
            }
            page.content = Load::Ready(Items::Library(Library {
                switches,
                contents: if none {
                    Load::Ready(Directory::default())
                } else {
                    Load::Loading
                },
            }));
            if none {
                return;
            }
            Request::FolderRoots { shown, hidden }
        }
    };
    page.request = request;
    page.generation = next;
    state.last_generation = next;
    fx.push(Effect::Fetch(next, page.request.clone()));
}

fn load_more(state: &mut State, fx: &mut Vec<Effect>) {
    let next = state.last_generation + 1;
    let rows = state.page_rows;
    let Some(page) = state.page_mut() else { return };
    let Load::Ready(Items::Albums(albums)) = &page.content else {
        return;
    };
    if page.more && !page.loading_more && page.cursor + rows.max(30) >= albums.len() {
        let offset = albums.len() as u32;
        page.loading_more = true;
        page.generation = next;
        state.last_generation = next;
        fx.push(Effect::Fetch(next, Request::Albums { offset }));
    }
}

/// Tells the player what plays after the current track. Nothing follows while stopped.
fn prepare(state: &State, fx: &mut Vec<Effect>) {
    let next = match state.status.state {
        PlayState::Stopped => None,
        // Nothing is loaded yet for a restored queue.
        _ if state.held.is_some() => None,
        // Too many failed in a row: the current one is left to finish.
        _ if state.failures >= PATIENCE => None,
        _ => state.queue.following().map(|e| (e.token, e.song.clone())),
    };
    fx.push(Effect::PrepareNext(next));
}

pub(crate) fn play_index(state: &mut State, index: usize, fx: &mut Vec<Effect>) {
    let Some(e) = state.queue.entries.get(index) else {
        return;
    };
    let (token, song) = (e.token, e.song.clone());
    state.held = None;
    state.queue.current = Some(index);
    state.status.state = PlayState::Loading;
    state.status.token = Some(token);
    state.status.position = Duration::ZERO;
    state.status.duration = song.duration;
    fx.push(Effect::Play(token, song));
    prepare(state, fx);
}

fn stop(state: &mut State, fx: &mut Vec<Effect>) {
    state.held = None;
    state.status.state = PlayState::Stopped;
    state.status.token = None;
    state.status.position = Duration::ZERO;
    fx.push(Effect::Stop);
    // A track prepared for after the stop must not play on its own.
    prepare(state, fx);
}

fn player(state: &mut State, event: PlayerEvent, fx: &mut Vec<Effect>) {
    let current = state.queue.current_entry().map(|e| e.token);
    match event {
        PlayerEvent::Started(token) => {
            // Clearing the broken marks can change what follows, so always
            // prepare again, even when the track was already current.
            if let Some(i) = state.queue.index_of(token) {
                state.failures = 0;
                state.queue.clear_broken();
                state.queue.current = Some(i);
                prepare(state, fx);
                listen::started(state, token, fx);
            }
        }
        PlayerEvent::Finished(token) if current == Some(token) => {
            match state.queue.step(1, false) {
                Some(i) if state.failures < PATIENCE => play_index(state, i, fx),
                _ => {
                    state.failures = 0;
                    state.queue.clear_broken();
                    stop(state, fx);
                }
            }
        }
        PlayerEvent::Finished(_) => {}
        PlayerEvent::Failed(token, message) => {
            let reason = message.message(state.lang);
            toast(state, playback_failed(state.lang, &reason));
            state.play_failure.count += 1;
            state.play_failure.token = token;
            state.play_failure.reason = reason;
            if current != Some(token) {
                // The prepared track failed: skip it and let the current one finish.
                if state.queue.following().is_some_and(|e| e.token == token) {
                    state.failures += 1;
                    state.queue.mark_broken(token);
                    prepare(state, fx);
                }
                return;
            }
            state.failures += 1;
            match state.queue.step(1, true) {
                Some(i) if state.failures < PATIENCE => play_index(state, i, fx),
                _ => {
                    state.failures = 0;
                    stop(state, fx);
                }
            }
        }
    }
}

pub(crate) fn add(
    state: &mut State,
    songs: Vec<acli_domain::Song>,
    next: bool,
    fx: &mut Vec<Effect>,
) {
    if songs.is_empty() {
        return;
    }
    let n = songs.len();
    state.queue.insert(songs, next);
    toast(state, queued(state.lang, n, next));
    prepare(state, fx);
}

/// Moves the cursor of the current list, skipping headers.
fn move_to(state: &mut State, to: isize) {
    if state.section == Section::Queue {
        let last = state.queue.entries.len().saturating_sub(1);
        state.queue_cursor = to.clamp(0, last as isize) as usize;
        return;
    }
    let Some(page) = state.page_mut() else { return };
    let Load::Ready(items) = &page.content else {
        return;
    };
    let last = items.len().saturating_sub(1) as isize;
    let forward = to > page.cursor as isize;
    let mut i = to.clamp(0, last) as usize;
    if matches!(items.row(i), Some(Row::Header(_) | Row::Group(_))) {
        i = if forward || i == 0 { i + 1 } else { i - 1 };
    }
    // A header that ends the list has nothing past it.
    if i as isize <= last {
        page.cursor = i;
    }
}

fn cursor(state: &State) -> isize {
    match state.section {
        Section::Queue => state.queue_cursor as isize,
        _ => state.page().map_or(0, |p| p.cursor as isize),
    }
}

fn move_by(state: &mut State, area: Focus, delta: isize, fx: &mut Vec<Effect>) {
    match area {
        Focus::Sidebar => {
            let i = (state.section.index() as isize)
                .saturating_add(delta)
                .clamp(0, Section::ALL.len() as isize - 1);
            let section = Section::ALL[i as usize];
            if section != state.section {
                switch(state, section, fx);
            }
        }
        Focus::List => move_to(state, cursor(state).saturating_add(delta)),
        Focus::Now => {}
    }
}

fn enter(state: &mut State, fx: &mut Vec<Effect>) {
    match state.focus {
        Focus::Sidebar => state.focus = Focus::List,
        Focus::Now => state.full = true,
        Focus::List if state.section == Section::Queue => {
            state.menu_play = None;
            play_index(state, state.queue_cursor, fx);
        }
        Focus::List => {
            let Some(page) = state.page() else { return };
            let items = match &page.content {
                Load::Ready(items) => items,
                Load::Failed(_) => return retry(state, fx),
                Load::Loading => return,
            };
            let (title, request) = match items.row(page.cursor) {
                Some(Row::Artist(a)) => (a.name.clone(), Request::ArtistAlbums(a.id.clone())),
                Some(Row::Album(a)) => (a.name.clone(), Request::AlbumSongs(a.id.clone())),
                Some(Row::Playlist(p)) => (p.name.clone(), Request::PlaylistSongs(p.id.clone())),
                Some(Row::Switch(_)) => return toggle_root(state, page.cursor, fx),
                Some(Row::Failed(_)) => return retry(state, fx),
                Some(Row::Folder(f)) => (f.name.clone(), Request::Directory(f.id.clone())),
                Some(Row::Song(_)) => {
                    // Play the list of songs from the selected one.
                    let Some((songs, index)) = items.songs_from(page.cursor) else {
                        return;
                    };
                    let songs = songs.to_vec();
                    state.menu_play = None;
                    state.queue.replace(songs, index);
                    state.queue_cursor = index;
                    play_index(state, index, fx);
                    return;
                }
                _ => return,
            };
            let next = self::page(state, title, request, fx);
            state.stacks[state.section.index()].push(next);
        }
    }
}

/// Asks again for what could not be read.
fn retry(state: &mut State, fx: &mut Vec<Effect>) {
    let Some(request) = state.page().map(|p| p.request.clone()) else {
        return;
    };
    let generation = fetch(state, request, fx);
    if let Some(page) = state.page_mut() {
        page.generation = generation;
        match &mut page.content {
            Load::Ready(Items::Library(library)) => library.contents = Load::Loading,
            content => *content = Load::Loading,
        }
    }
}

/// Opens a level over the current list, leaving whatever covers it.
pub(crate) fn open(state: &mut State, title: String, request: Request, fx: &mut Vec<Effect>) {
    state.full = false;
    state.focus = Focus::List;
    // The queue has no levels of its own.
    if state.section == Section::Queue {
        switch(state, Section::Albums, fx);
    }
    let next = page(state, title, request, fx);
    state.stacks[state.section.index()].push(next);
}

pub(crate) fn remove_at(state: &mut State, index: usize, fx: &mut Vec<Effect>) {
    let was_current = state.queue.remove(index);
    let last = state.queue.entries.len().saturating_sub(1);
    // The cursor stays on its entry.
    if index < state.queue_cursor {
        state.queue_cursor -= 1;
    }
    state.queue_cursor = state.queue_cursor.min(last);
    if was_current && state.held.is_some() {
        // Still paused, now on the start of what follows.
        match state.queue.current_entry() {
            Some(e) => {
                let (token, duration) = (e.token, e.song.duration);
                state.held = Some((token, Duration::ZERO));
                state.status.token = Some(token);
                state.status.position = Duration::ZERO;
                state.status.duration = duration;
            }
            None => stop(state, fx),
        }
    } else if was_current && state.status.state != PlayState::Stopped {
        match state.queue.current {
            Some(i) => play_index(state, i, fx),
            None => stop(state, fx),
        }
    } else {
        prepare(state, fx);
    }
}

fn enqueue(state: &mut State, next: bool, fx: &mut Vec<Effect>) {
    let Some(page) = state.page() else { return };
    let Load::Ready(items) = &page.content else {
        return;
    };
    let request = match items.row(page.cursor) {
        Some(Row::Song(s)) => {
            let song = s.clone();
            return add(state, vec![song], next, fx);
        }
        Some(Row::Album(a)) => Request::AlbumSongs(a.id.clone()),
        Some(Row::Playlist(p)) => Request::PlaylistSongs(p.id.clone()),
        Some(Row::Folder(f)) => Request::FolderSongs(f.id.clone()),
        _ => return,
    };
    let generation = fetch(state, request, fx);
    state.pending_adds.insert(generation, next);
}

fn seek(state: &mut State, to: Duration, fx: &mut Vec<Effect>) {
    if state.status.state == PlayState::Stopped {
        return;
    }
    let last = state.status.duration.map(|d| d.saturating_sub(SEEK_MARGIN));
    let to = last.map_or(to, |last| to.min(last));
    state.status.position = to;
    match &mut state.held {
        // Moves where playing will start: there is nothing to seek yet.
        Some((_, position)) => *position = to,
        None => fx.push(Effect::Seek(to)),
    }
}

/// Starts a restored queue where it was left.
fn resume_held(state: &mut State, (token, position): (u64, Duration), fx: &mut Vec<Effect>) {
    let Some(i) = state.queue.index_of(token) else {
        return;
    };
    play_index(state, i, fx);
    if !position.is_zero() {
        seek(state, position, fx);
    }
}

fn set_volume(state: &mut State, volume: f32, fx: &mut Vec<Effect>) {
    let v = (volume.clamp(0.0, 1.0) * 100.0).round() / 100.0;
    state.status.volume = v;
    fx.push(Effect::Volume(v));
}

/// What still works while only the stage is on screen.
fn ambient_allows(action: Action) -> bool {
    !matches!(
        action,
        Action::Up
            | Action::Down
            | Action::Top
            | Action::Bottom
            | Action::PageUp
            | Action::PageDown
            | Action::Enter
            | Action::ToggleRoot(_)
            | Action::FocusNext
            | Action::FocusPrev
            | Action::Go(_)
            | Action::ToggleBrowse
            | Action::Append
            | Action::PlayNext
            | Action::Remove
            | Action::Search
            | Action::ToggleSidebar
            | Action::FullScreen
            | Action::Lyrics
            | Action::ScanLibrary
            | Action::ToggleFavorite
            | Action::Rate
            | Action::SetRating(_)
            | Action::ContextMenu
    ) && !action.edits_playlists()
}

impl State {
    /// Whether the key of `action` would do something on the base view, with no
    /// panel, gallery or question over it. The command palette lists only those.
    pub fn usable(&self, action: Action) -> bool {
        // The full screen view hides the list and the panels.
        let hidden_by_full = matches!(
            action,
            Action::Up
                | Action::Down
                | Action::Top
                | Action::Bottom
                | Action::PageUp
                | Action::PageDown
                | Action::Enter
                | Action::FocusNext
                | Action::FocusPrev
                | Action::Search
                | Action::Append
                | Action::PlayNext
                | Action::Remove
                | Action::ToggleSidebar
                | Action::ToggleStage
                | Action::ScanLibrary
        );
        if self.ambient && !ambient_allows(action) || self.full && hidden_by_full {
            return false;
        }
        let queued = !self.queue.entries.is_empty();
        match action {
            Action::PlayPause | Action::Next | Action::Previous => queued,
            Action::SeekBack | Action::SeekForward => self.status.state != PlayState::Stopped,
            Action::Remove => self.section == Section::Queue && queued,
            Action::Append | Action::PlayNext => {
                self.section != Section::Queue
                    && self.page().is_some_and(|page| {
                        matches!(&page.content, Load::Ready(items) if matches!(
                            items.row(page.cursor),
                            Some(Row::Song(_) | Row::Album(_) | Row::Playlist(_) | Row::Folder(_))
                        ))
                    })
            }
            Action::ScanLibrary => self.scan.is_none() && self.vacancy() == Some(Vacancy::Library),
            Action::AddToPlaylist => self.subject().is_some_and(|s| playlists::has_songs(&s)),
            Action::AddQueueToPlaylist => queued,
            Action::RenamePlaylist | Action::DeletePlaylist => {
                self.target_list().is_some_and(|p| !p.read_only)
            }
            Action::RemoveFromPlaylist => self.within().is_some(),
            Action::MoveUp => self.within().is_some_and(|w| w.index > 0),
            Action::MoveDown => self.within().is_some_and(|w| w.index + 1 < w.seen.len()),
            Action::ContextMenu => self
                .subject()
                .is_some_and(|s| !s.commands(!self.no_favorites).is_empty()),
            Action::ToggleFavorite => {
                !self.no_favorites && self.subject().is_some_and(|s| s.target().is_some())
            }
            Action::FavoritePlaying => !self.no_favorites && self.queue.current_entry().is_some(),
            Action::Rate | Action::SetRating(_) => self
                .subject()
                .and_then(|s| s.target())
                .is_some_and(|t| t.rateable()),
            Action::Back => {
                let deeper = self.stacks[self.section.index()].len() > 1;
                self.ambient
                    || self.full
                    || self.focus == Focus::Now
                    || self.focus == Focus::List && (deeper || !self.hide_sidebar)
            }
            _ => true,
        }
    }
}

/// Handles what belongs to the open gallery; returns whether it did.
fn in_gallery(state: &mut State, action: Action, fx: &mut Vec<Effect>) -> bool {
    let Some(g) = &mut state.gallery else {
        return false;
    };
    let tab = g.tab;
    let at = g.cursor[tab] as isize;
    let to = |i: isize| i.clamp(0, g.len[tab].saturating_sub(1) as isize) as usize;
    match action {
        Action::Up => g.cursor[tab] = to(at - 1),
        Action::Down => g.cursor[tab] = to(at + 1),
        Action::PageUp => g.cursor[tab] = to(at - 10),
        Action::PageDown => g.cursor[tab] = to(at + 10),
        Action::Top => g.cursor[tab] = 0,
        Action::Bottom => g.cursor[tab] = to(isize::MAX),
        Action::Scroll(_, delta) => g.cursor[tab] = to(at.saturating_add(delta)),
        Action::Select(_, i) => g.cursor[tab] = to(i as isize),
        Action::FocusNext | Action::FocusPrev => g.tab = 1 - tab,
        Action::GalleryTab(i) => g.tab = i.min(1),
        Action::Enter => {
            fx.push(Effect::SelectArt(tab, g.cursor[tab]));
            state.gallery = None;
        }
        Action::Back | Action::Gallery => state.gallery = None,
        Action::Append
        | Action::PlayNext
        | Action::Remove
        | Action::Focus(_)
        | Action::ToggleFavorite
        | Action::Rate
        | Action::SetRating(_)
        | Action::ContextMenu => {}
        a if a.edits_playlists() => {}
        // Anything that changes the view closes the gallery first.
        Action::Search
        | Action::Help
        | Action::FullScreen
        | Action::Lyrics
        | Action::Ambient
        | Action::Go(_)
        | Action::OpenSettings
        | Action::ScanLibrary
        | Action::ToggleBrowse => {
            state.gallery = None;
            return false;
        }
        _ => return false,
    }
    true
}

/// Handles what belongs to the open settings panel; returns whether it did.
fn in_settings(state: &mut State, action: Action, fx: &mut Vec<Effect>) -> bool {
    let Some(cursor) = state.settings_panel else {
        return false;
    };
    let last = state.settings_rows() as isize - 1;
    let to = |i: isize| Some(i.clamp(0, last) as usize);
    let at = cursor as isize;
    match action {
        Action::Up => state.settings_panel = to(at - 1),
        Action::Down => state.settings_panel = to(at + 1),
        Action::PageUp | Action::Top => state.settings_panel = to(0),
        Action::PageDown | Action::Bottom => state.settings_panel = to(last),
        Action::SettingsMove(delta) => {
            state.settings_panel = to(at.saturating_add(delta as isize));
        }
        Action::Enter => change_setting(state, cursor, fx),
        Action::SettingsActivate(i) => change_setting(state, i, fx),
        Action::Back | Action::OpenSettings | Action::CloseSettings => state.settings_panel = None,
        // These would act on what the panel covers.
        Action::FocusNext
        | Action::FocusPrev
        | Action::Append
        | Action::PlayNext
        | Action::Remove
        | Action::Focus(_)
        | Action::Select(..)
        | Action::Scroll(..)
        | Action::ToggleFavorite
        | Action::Rate
        | Action::SetRating(_)
        | Action::ContextMenu => {}
        a if a.edits_playlists() => {}
        // Anything that changes the view closes the panel first.
        Action::Search
        | Action::Help
        | Action::FullScreen
        | Action::Lyrics
        | Action::Ambient
        | Action::Gallery
        | Action::ScanLibrary
        | Action::Go(_) => {
            state.settings_panel = None;
            return false;
        }
        _ => return false,
    }
    true
}

/// Moves one setting to its next value.
fn change_setting(state: &mut State, index: usize, fx: &mut Vec<Effect>) {
    let Some(setting) = Setting::ALL.get(index) else {
        return toggle_folder(state, index, fx);
    };
    state.settings_panel = Some(index);
    let same_as = match setting {
        Setting::Volume => {
            let volume = state.status.volume;
            let next = if volume >= 0.995 { 0.0 } else { volume + 0.1 };
            return set_volume(state, next, fx);
        }
        Setting::Character => return fx.push(Effect::CycleArt(0)),
        Setting::Scene => return fx.push(Effect::CycleArt(1)),
        Setting::Theme => return next_theme(state),
        Setting::ReplayGain => {
            state.replaygain = state.replaygain.next();
            state.chosen_replaygain = Some(state.replaygain);
            return fx.push(Effect::ReplayGain(state.replaygain));
        }
        Setting::Scrobble => {
            state.scrobble = !state.scrobble;
            state.chosen_scrobble = Some(state.scrobble);
            return;
        }
        Setting::Shuffle => Action::Shuffle,
        Setting::Repeat => Action::Repeat,
        Setting::Sidebar => Action::ToggleSidebar,
        Setting::Stage => Action::ToggleStage,
        Setting::Cover => Action::ToggleCover,
        Setting::Viz => Action::CycleViz,
        Setting::Motion => Action::CycleMotion,
        Setting::Browse => Action::ToggleBrowse,
    };
    action(state, same_as, fx);
}

/// Chooses the theme after the one in use.
fn next_theme(state: &mut State) {
    let current = state.themes.iter().position(|n| n == state.theme_name());
    let next = current.map_or(0, |i| (i + 1) % state.themes.len());
    if let Some(name) = state.themes.get(next) {
        state.theme = Some(name.clone());
    }
}

/// Shows or hides the library root listed at the panel row `index`.
fn toggle_folder(state: &mut State, index: usize, fx: &mut Vec<Effect>) {
    let Some(root) = state.music_folders.get(index - Setting::ALL.len()) else {
        return;
    };
    let id = root.id.as_str().to_string();
    state.settings_panel = Some(index);
    flip_root(state, id, fx);
}

/// Shows or hides the root whose switch is on `row` of the list.
fn toggle_root(state: &mut State, row: usize, fx: &mut Vec<Effect>) {
    let Some(Load::Ready(items)) = state.page().map(|p| &p.content) else {
        return;
    };
    let Some(Row::Switch(switch)) = items.row(row) else {
        return;
    };
    let id = switch.root.id.as_str().to_string();
    state.focus = Focus::List;
    flip_root(state, id, fx);
    // Still on that switch, to go on switching.
    if state.switch_at(row)
        && let Some(page) = state.page_mut()
    {
        page.cursor = row;
    }
}

fn flip_root(state: &mut State, id: String, fx: &mut Vec<Effect>) {
    if !state.hidden_folders.remove(&id) {
        state.hidden_folders.insert(id);
    }
    reload_library(state, fx);
}

/// What is listed or was found may belong to a root that is now hidden: start
/// those sections again at the top, now if on screen or on the next visit.
/// Playlists and the queue are the user's own lists and stay.
pub(crate) fn reload_library(state: &mut State, fx: &mut Vec<Effect>) {
    const LIBRARY: [Section; 4] = [
        Section::Artists,
        Section::Albums,
        Section::Random,
        Section::Favorites,
    ];
    if state.stacks.iter().flatten().any(searching) {
        state.query.clear();
        state.search_due = None;
        drop_search(state);
    }
    state.remote_search = None;
    state.album_play = None;
    for section in LIBRARY {
        state.stacks[section.index()].clear();
    }
    if LIBRARY.contains(&state.section) {
        go(state, state.section, fx);
    }
}

fn action(state: &mut State, action: Action, fx: &mut Vec<Effect>) {
    if playlists::in_dialog(state, action, fx)
        || scan::in_question(state, action, fx)
        || in_gallery(state, action, fx)
        || in_settings(state, action, fx)
        || menu::in_menu(state, action, fx)
        || state.ambient && !ambient_allows(action)
        || lyrics::scroll(state, action)
    {
        return;
    }
    match action {
        Action::Up => move_by(state, state.focus, -1, fx),
        Action::Down => move_by(state, state.focus, 1, fx),
        Action::Top => move_by(state, state.focus, isize::MIN / 2, fx),
        Action::Bottom => move_by(state, state.focus, isize::MAX / 2, fx),
        Action::PageUp => move_by(state, state.focus, -(state.page_rows.max(1) as isize), fx),
        Action::PageDown => move_by(state, state.focus, state.page_rows.max(1) as isize, fx),
        Action::Crumb(depth) => {
            let stack = &mut state.stacks[state.section.index()];
            let mut searched = false;
            while stack.len() > depth + 1 {
                searched |= stack.pop().is_some_and(|p| searching(&p));
            }
            if searched {
                state.query.clear();
                drop_search(state);
            }
            state.focus = Focus::List;
        }
        Action::Back => {
            if state.help {
                state.help = false;
            } else if state.ambient {
                state.ambient = false;
            } else if state.full {
                state.full = false;
            } else if state.focus == Focus::Now {
                state.focus = Focus::List;
            } else if state.focus == Focus::List {
                let stack = &mut state.stacks[state.section.index()];
                if stack.len() > 1 {
                    if stack.pop().is_some_and(|p| searching(&p)) {
                        state.query.clear();
                        drop_search(state);
                    }
                } else if !state.hide_sidebar {
                    state.focus = Focus::Sidebar;
                }
            }
        }
        Action::Enter => enter(state, fx),
        Action::ToggleRoot(row) => toggle_root(state, row, fx),
        Action::FocusNext | Action::FocusPrev => {
            let mut areas = vec![Focus::Sidebar, Focus::List, Focus::Now];
            areas.retain(|f| match f {
                Focus::Sidebar => !state.hide_sidebar,
                Focus::Now => state.now_visible,
                Focus::List => true,
            });
            let at = areas.iter().position(|f| *f == state.focus).unwrap_or(0);
            let step = if action == Action::FocusNext {
                1
            } else {
                areas.len() - 1
            };
            state.focus = areas[(at + step) % areas.len()];
        }
        Action::Go(section) => {
            state.full = false;
            state.focus = Focus::List;
            switch(state, section, fx);
        }
        Action::PlayPause => match state.status.state {
            PlayState::Playing | PlayState::Loading => {
                state.status.state = PlayState::Paused;
                fx.push(Effect::Pause);
            }
            PlayState::Paused => match state.held {
                Some(held) => resume_held(state, held, fx),
                None => {
                    state.status.state = PlayState::Playing;
                    fx.push(Effect::Resume);
                }
            },
            PlayState::Stopped => play_index(state, state.queue.current.unwrap_or(0), fx),
        },
        Action::Play => {
            if matches!(state.status.state, PlayState::Paused | PlayState::Stopped) {
                self::action(state, Action::PlayPause, fx);
            }
        }
        Action::Pause => {
            if matches!(state.status.state, PlayState::Playing | PlayState::Loading) {
                self::action(state, Action::PlayPause, fx);
            }
        }
        Action::Stop => {
            state.menu_play = None;
            if state.status.state != PlayState::Stopped {
                stop(state, fx);
            }
        }
        Action::SeekBy(micros) => {
            let by = Duration::from_micros(micros.unsigned_abs());
            let at = state.status.position;
            let to = if micros < 0 {
                at.saturating_sub(by)
            } else {
                at.saturating_add(by)
            };
            seek(state, to, fx);
        }
        Action::SeekTo(to) => seek(state, to, fx),
        Action::SetVolume(v) => {
            if v.is_finite() {
                set_volume(state, v, fx);
            }
        }
        Action::SetTheme(i) => {
            if let Some(name) = state.themes.get(i) {
                state.theme = Some(name.clone());
            }
        }
        Action::SetScene(i) => {
            if i < state.scenes.len() {
                // An open gallery would keep previewing its own row.
                state.gallery = None;
                // Row 0 of the scenes tab is "at random".
                fx.push(Effect::SelectArt(1, i + 1));
            }
        }
        Action::KeepSearch => {
            state.remote_search = state.page().filter(|p| searching(p)).map(|p| RemoteSearch {
                generation: p.generation,
                results: Load::Loading,
            });
        }
        Action::PlayFound(index) => {
            let Some(RemoteSearch {
                results: Load::Ready(found),
                ..
            }) = &state.remote_search
            else {
                return;
            };
            if index < found.songs.len() {
                let songs = found.songs.clone();
                // An album still on its way must not replace this later.
                state.album_play = None;
                state.menu_play = None;
                state.queue.replace(songs, index);
                state.queue_cursor = index;
                play_index(state, index, fx);
            }
        }
        Action::PlayAlbum(index) => {
            let Some(RemoteSearch {
                results: Load::Ready(found),
                ..
            }) = &state.remote_search
            else {
                return;
            };
            if let Some(id) = found.albums.get(index).map(|a| a.id.clone()) {
                let generation = fetch(state, Request::AlbumSongs(id), fx);
                state.menu_play = None;
                state.album_play = Some((generation, Load::Loading));
            }
        }
        Action::Next => {
            if let Some(i) = state.queue.step(1, true) {
                play_index(state, i, fx);
            }
        }
        Action::Previous => {
            let restart = state.status.position > Duration::from_secs(3);
            match state.queue.step(-1, true) {
                Some(i) if !restart => play_index(state, i, fx),
                _ => seek(state, Duration::ZERO, fx),
            }
        }
        Action::SeekBack => seek(state, state.status.position.saturating_sub(SEEK_STEP), fx),
        Action::SeekForward => seek(state, state.status.position + SEEK_STEP, fx),
        Action::SeekRatio(r) => {
            // `Duration::mul_f32` panics on NaN, so a non-finite ratio is ignored.
            if let Some(d) = state.status.duration.filter(|_| r.is_finite()) {
                seek(state, d.mul_f32(r.clamp(0.0, 1.0)), fx);
            }
        }
        Action::VolumeDown | Action::VolumeUp => {
            let step = if action == Action::VolumeUp {
                0.05
            } else {
                -0.05
            };
            set_volume(state, state.status.volume + step, fx);
        }
        Action::Shuffle => {
            state.queue.shuffle = !state.queue.shuffle;
            state.queue.reorder();
            prepare(state, fx);
        }
        Action::Repeat => {
            state.queue.repeat = match state.queue.repeat {
                Repeat::Off => Repeat::All,
                Repeat::All => Repeat::One,
                Repeat::One => Repeat::Off,
            };
            prepare(state, fx);
        }
        Action::Append => enqueue(state, false, fx),
        Action::PlayNext => enqueue(state, true, fx),
        Action::Remove => {
            if state.section != Section::Queue || state.queue.entries.is_empty() {
                return;
            }
            remove_at(state, state.queue_cursor, fx);
        }
        Action::Search => {
            state.full = false;
            state.help = false;
            state.typing = true;
        }
        Action::SearchChar(c) => {
            if state.typing {
                state.query.push(c);
                state.search_due = Some(SEARCH_DELAY);
            }
        }
        Action::SearchBackspace => {
            if state.typing && state.query.pop().is_some() {
                if state.query.trim().chars().count() < SEARCH_MIN {
                    state.search_due = None;
                    drop_search(state);
                } else {
                    state.search_due = Some(SEARCH_DELAY);
                }
            }
        }
        Action::SearchCancel => {
            state.typing = false;
            state.search_due = None;
            state.query.clear();
            state.focus = Focus::List;
            drop_search(state);
        }
        Action::SearchBlur | Action::SearchSubmit => {
            state.typing = false;
            if state.search_due.is_some() {
                run_search(state, fx);
            }
            if action == Action::SearchSubmit {
                state.focus = Focus::List;
            }
        }
        Action::ToggleSidebar => {
            state.hide_sidebar = !state.hide_sidebar;
            if state.hide_sidebar && state.focus == Focus::Sidebar {
                state.focus = Focus::List;
            }
        }
        Action::ToggleStage => state.hide_stage = !state.hide_stage,
        Action::Gallery => {
            state.help = false;
            state.gallery = Some(Gallery::default());
        }
        // Only meaningful while the gallery is open.
        Action::GalleryTab(_) => {}
        Action::ShuffleArt => fx.push(Effect::ShuffleArt),
        Action::Ambient => {
            state.ambient = !state.ambient;
            state.help = false;
        }
        Action::CycleMotion => {
            let (next, name) = match state.motion {
                Motion::Full => (Motion::Reduced, Text::AnimationsReduced),
                Motion::Reduced => (Motion::Off, Text::AnimationsOff),
                Motion::Off => (Motion::Full, Text::AnimationsFull),
            };
            state.motion = next;
            toast(state, name.get(state.lang));
        }
        Action::CycleViz => {
            state.viz = match state.viz {
                Viz::Spectrum => Viz::Mirror,
                Viz::Mirror => Viz::Scope,
                Viz::Scope => Viz::Off,
                Viz::Off => Viz::Spectrum,
            };
        }
        Action::FullScreen => state.full = !state.full,
        Action::Lyrics => lyrics::toggle(state),
        Action::ToggleCover => state.hide_cover = !state.hide_cover,
        Action::ToggleBrowse => {
            state.browse = state.browse.toggled();
            state.chosen_browse = Some(state.browse);
            // The other mode's pages mean nothing now: start again at its root.
            state.stacks[Section::Artists.index()].clear();
            state.full = false;
            state.focus = Focus::List;
            switch(state, Section::Artists, fx);
            let mode = match state.browse {
                Browse::Tags => Text::BrowseTags,
                Browse::Folders => Text::BrowseFolders,
            };
            toast(state, mode.get(state.lang));
        }
        Action::ScanLibrary => scan::offer(state),
        Action::Help => state.help = !state.help,
        // Nothing stays between the palette and the view it acts on.
        Action::CommandPalette => {
            state.help = false;
            state.settings_panel = None;
            state.gallery = None;
            state.menu = None;
            if state.scan == Some(Scan::Asking) {
                state.scan = None;
            }
        }
        Action::OpenSettings => {
            state.help = false;
            state.ambient = false;
            state.typing = false;
            state.settings_panel = Some(0);
            if state.music_folders.is_empty() && state.folders_fetch.is_none() {
                state.folders_fetch = Some(fetch(state, Request::MusicFolders, fx));
            }
        }
        // Only meaningful while the panel is open.
        Action::CloseSettings | Action::SettingsMove(_) | Action::SettingsActivate(_) => {}
        Action::Quit => {
            state.quit = true;
            fx.push(Effect::Stop);
        }
        Action::Focus(f) => state.focus = f,
        Action::Select(area, i) => {
            state.focus = area;
            match area {
                Focus::Sidebar => {
                    if let Some(s) = Section::ALL.get(i) {
                        switch(state, *s, fx);
                    }
                }
                Focus::List => move_to(state, i as isize),
                Focus::Now => {}
            }
        }
        Action::Scroll(area, delta) => move_by(state, area, delta, fx),
        Action::ToggleFavorite => {
            if let Some(subject) = state.subject() {
                menu::toggle_favorite(state, &subject, fx);
            }
        }
        Action::FavoritePlaying => {
            if let Some(entry) = state.queue.current_entry() {
                let subject = Subject::Song {
                    song: Box::new(entry.song.clone()),
                    queued: Some(entry.token),
                    list: Vec::new(),
                    index: 0,
                };
                menu::toggle_favorite(state, &subject, fx);
            }
        }
        Action::Rate => menu::show(state, true),
        Action::SetRating(stars) => {
            if let Some(subject) = state.subject() {
                marks::request(state, &subject, Change::Rate(stars), fx);
            }
        }
        Action::ContextMenu => menu::show(state, false),
        // Only meaningful while the menu is open.
        Action::MenuChoose(_) | Action::MenuClose => {}
        Action::AddToPlaylist => {
            if let Some(subject) = state.subject() {
                playlists::add_subject(state, &subject, fx);
            }
        }
        Action::AddQueueToPlaylist => playlists::add_queue(state, fx),
        Action::NewPlaylist => playlists::new_list(state),
        Action::RenamePlaylist => {
            if let Some(list) = state.target_list() {
                playlists::rename(state, &list);
            }
        }
        Action::DeletePlaylist => {
            if let Some(list) = state.target_list() {
                playlists::delete(state, &list);
            }
        }
        Action::RemoveFromPlaylist | Action::MoveUp | Action::MoveDown => {
            if let Some(within) = state.within() {
                match action {
                    Action::MoveUp => playlists::shift(state, within, false, fx),
                    Action::MoveDown => playlists::shift(state, within, true, fx),
                    _ => playlists::remove(state, within, fx),
                }
            } else {
                playlists::refuse_entries(state);
            }
        }
        // Only meaningful while a dialog is open.
        Action::DialogChar(_) | Action::DialogErase | Action::DialogChoose(_) => {}
    }
}
