use std::time::Duration;

use acli_domain::{PlayState, PlayerEvent};

use crate::{
    ALBUM_PAGE, Action, Effect, Focus, Gallery, Items, Load, Motion, Msg, Page, Repeat, Request,
    Row, Section, State, Toast, Viz,
};

const SEEK_STEP: Duration = Duration::from_secs(10);

/// Applies a message to the state and returns the work to do.
pub fn update(state: &mut State, msg: Msg) -> Vec<Effect> {
    let mut fx = Vec::new();
    match msg {
        Msg::Init => go(state, state.section, &mut fx),
        Msg::Action(a) => action(state, a, &mut fx),
        Msg::Player(e) => player(state, e, &mut fx),
        Msg::Status(mut s) => {
            // Fall back to the library duration when the decoder reports none.
            s.duration = s
                .duration
                .or_else(|| state.queue.current_entry()?.song.duration);
            state.status = s;
        }
        Msg::Loaded(generation, result) => loaded(state, generation, result, &mut fx),
        Msg::Notice(text) => toast(state, text),
        Msg::Tick(dt) => {
            for t in &mut state.toasts {
                t.left = t.left.saturating_sub(dt);
            }
            state.toasts.retain(|t| !t.left.is_zero());
            if let Some(left) = state.search_due {
                state.search_due = Some(left.saturating_sub(dt));
                if left <= dt {
                    run_search(state, &mut fx);
                }
            }
        }
    }
    load_more(state, &mut fx);
    fx
}

fn toast(state: &mut State, text: impl Into<String>) {
    state.toasts.push(Toast {
        text: text.into(),
        left: Duration::from_secs(4),
    });
    if state.toasts.len() > 3 {
        state.toasts.remove(0);
    }
}

fn fetch(state: &mut State, request: Request, fx: &mut Vec<Effect>) -> u64 {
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
        Section::Artists => Request::Artists,
        Section::Albums => Request::Albums { offset: 0 },
        Section::Random => Request::Random,
        Section::Playlists => Request::Playlists,
        Section::Queue => return,
    };
    let stack = &state.stacks[section.index()];
    let reload = stack.is_empty()
        || (again && section == Section::Random)
        || matches!(stack.first().map(|p| &p.content), Some(Load::Failed(_)));
    if reload {
        let root = page(state, section.title().into(), request, fx);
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
    let title = format!("Búsqueda «{query}»");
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
    if let Some(next) = state.pending_adds.remove(&generation) {
        match result {
            Ok(Items::Songs(songs)) => add(state, songs, next, fx),
            Ok(_) => {}
            Err(e) => toast(state, e),
        }
        return;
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
                (content, items) => {
                    // Start on the first selectable row.
                    page.cursor = usize::from(matches!(items, Items::Search(_)));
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
        Err(e) => page.content = Load::Failed(e),
    }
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
        _ => state.queue.following().map(|e| (e.token, e.song.clone())),
    };
    fx.push(Effect::PrepareNext(next));
}

fn play_index(state: &mut State, index: usize, fx: &mut Vec<Effect>) {
    let Some(e) = state.queue.entries.get(index) else {
        return;
    };
    let (token, song) = (e.token, e.song.clone());
    state.queue.current = Some(index);
    state.status.state = PlayState::Loading;
    state.status.token = Some(token);
    state.status.position = Duration::ZERO;
    state.status.duration = song.duration;
    fx.push(Effect::Play(token, song));
    prepare(state, fx);
}

fn stop(state: &mut State, fx: &mut Vec<Effect>) {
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
            }
        }
        PlayerEvent::Finished(token) if current == Some(token) => {
            match state.queue.step(1, false) {
                Some(i) if state.failures < 3 => play_index(state, i, fx),
                _ => {
                    state.failures = 0;
                    state.queue.clear_broken();
                    stop(state, fx);
                }
            }
        }
        PlayerEvent::Finished(_) => {}
        PlayerEvent::Failed(token, message) => {
            toast(state, format!("No se pudo reproducir: {message}"));
            if current != Some(token) {
                // The prepared track failed: skip it and let the current one finish.
                if state.queue.following().is_some_and(|e| e.token == token) {
                    state.failures += 1;
                    state.queue.mark_broken(token);
                    if state.failures < 3 {
                        prepare(state, fx);
                    } else {
                        fx.push(Effect::PrepareNext(None));
                    }
                }
                return;
            }
            state.failures += 1;
            match state.queue.step(1, true) {
                Some(i) if state.failures < 3 => play_index(state, i, fx),
                _ => {
                    state.failures = 0;
                    stop(state, fx);
                }
            }
        }
    }
}

fn add(state: &mut State, songs: Vec<acli_domain::Song>, next: bool, fx: &mut Vec<Effect>) {
    if songs.is_empty() {
        return;
    }
    let n = songs.len();
    state.queue.insert(songs, next);
    let place = if next {
        "a continuación"
    } else {
        "al final de la cola"
    };
    toast(state, format!("{n} tema(s) {place}"));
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
    if matches!(items.row(i), Some(Row::Header(_))) {
        i = if forward || i == 0 { i + 1 } else { i - 1 };
    }
    page.cursor = i;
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
                .clamp(0, 4);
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
        Focus::List if state.section == Section::Queue => play_index(state, state.queue_cursor, fx),
        Focus::List => {
            let Some(page) = state.page() else { return };
            let items = match &page.content {
                Load::Ready(items) => items,
                Load::Failed(_) => {
                    let request = page.request.clone();
                    let generation = fetch(state, request, fx);
                    if let Some(p) = state.page_mut() {
                        p.generation = generation;
                        p.content = Load::Loading;
                    }
                    return;
                }
                Load::Loading => return,
            };
            let (title, request) = match items.row(page.cursor) {
                Some(Row::Artist(a)) => (a.name.clone(), Request::ArtistAlbums(a.id.clone())),
                Some(Row::Album(a)) => (a.name.clone(), Request::AlbumSongs(a.id.clone())),
                Some(Row::Playlist(p)) => (p.name.clone(), Request::PlaylistSongs(p.id.clone())),
                Some(Row::Song(_)) => {
                    // Play the list of songs from the selected one.
                    let (songs, index) = match items {
                        Items::Songs(s) => (s.clone(), page.cursor),
                        Items::Search(r) => {
                            let first = items.len() - r.songs.len();
                            (r.songs.clone(), page.cursor.saturating_sub(first))
                        }
                        _ => return,
                    };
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
        _ => return,
    };
    let generation = fetch(state, request, fx);
    state.pending_adds.insert(generation, next);
}

fn seek(state: &mut State, to: Duration, fx: &mut Vec<Effect>) {
    if state.status.state == PlayState::Stopped {
        return;
    }
    let to = state.status.duration.map_or(to, |d| to.min(d));
    state.status.position = to;
    fx.push(Effect::Seek(to));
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
            | Action::FocusNext
            | Action::FocusPrev
            | Action::Go(_)
            | Action::Append
            | Action::PlayNext
            | Action::Remove
            | Action::Search
            | Action::ToggleSidebar
            | Action::FullScreen
    )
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
        Action::Append | Action::PlayNext | Action::Remove | Action::Focus(_) => {}
        // Anything that changes the view closes the gallery first.
        Action::Search | Action::Help | Action::FullScreen | Action::Ambient | Action::Go(_) => {
            state.gallery = None;
            return false;
        }
        _ => return false,
    }
    true
}

fn action(state: &mut State, action: Action, fx: &mut Vec<Effect>) {
    if in_gallery(state, action, fx) || state.ambient && !ambient_allows(action) {
        return;
    }
    match action {
        Action::Up => move_by(state, state.focus, -1, fx),
        Action::Down => move_by(state, state.focus, 1, fx),
        Action::Top => move_by(state, state.focus, isize::MIN / 2, fx),
        Action::Bottom => move_by(state, state.focus, isize::MAX / 2, fx),
        Action::PageUp => move_by(state, state.focus, -(state.page_rows.max(1) as isize), fx),
        Action::PageDown => move_by(state, state.focus, state.page_rows.max(1) as isize, fx),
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
            PlayState::Paused => {
                state.status.state = PlayState::Playing;
                fx.push(Effect::Resume);
            }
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
            let was_current = state.queue.remove(state.queue_cursor);
            move_to(state, state.queue_cursor as isize);
            if was_current && state.status.state != PlayState::Stopped {
                match state.queue.current {
                    Some(i) => play_index(state, i, fx),
                    None => stop(state, fx),
                }
            } else {
                prepare(state, fx);
            }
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
                Motion::Full => (Motion::Reduced, "reducidas"),
                Motion::Reduced => (Motion::Off, "apagadas"),
                Motion::Off => (Motion::Full, "completas"),
            };
            state.motion = next;
            toast(state, format!("Animaciones: {name}"));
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
        Action::ToggleCover => state.hide_cover = !state.hide_cover,
        Action::Help => state.help = !state.help,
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
    }
}
