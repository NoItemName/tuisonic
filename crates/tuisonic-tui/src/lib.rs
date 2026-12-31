//! Terminal UI: views, widgets, themes and key bindings.

mod art;
mod cover;
mod keys;
mod login;
mod lyrics;
mod memory;
mod menu;
mod palette;
mod panel;
mod picture;
mod playlists;
mod prompt;
mod scan;
mod stage;
mod terminal;
#[cfg(test)]
mod tests;
mod theme;
mod ui;
mod viz;
mod wave;

use std::{
    io::{self, Write as _},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{
    Terminal,
    backend::Backend,
    layout::{Position, Rect, Size},
};
use ratatui_image::protocol::Protocol;
use tokio::runtime::Handle;
use tuisonic_app::{
    ALBUM_PAGE, Action, Effect, Focus, Items, Motion, Msg, Request, Scan, State, update,
};
use tuisonic_art::Mood;
use tuisonic_domain::{
    AlbumOrder, Change, CoverId, Directory, Folder, FolderId, MusicFolderId, MusicSource,
    PlayState, Player, PlayerEvent, PlaylistJob, PlaylistReport, SearchResults, Song, SongId,
    SourceError, Target, scrobble_failed, unknown_theme,
};

const FRAME: Duration = Duration::from_millis(33);
/// Slower pace while the stage is on screen.
const STAGE_FRAME: Duration = Duration::from_millis(50);
const IDLE: Duration = Duration::from_millis(200);
/// Stage pace with reduced animations: 8 frames per second.
const CALM_FRAME: Duration = Duration::from_millis(125);
/// How often playback is looked at when nothing animates.
const STILL_POLL: Duration = Duration::from_millis(100);
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Results coming back from background tasks.
enum Reply {
    /// The last two say that the server was not reached, and that nobody
    /// waits for it.
    Loaded(u64, Result<Items, String>, bool, bool),
    Cover(String, Box<art::Art>),
    Encoded(String, Size, Option<Protocol>),
    /// A frame of the stage; not one of the pending requests.
    Painted(Box<picture::Encoded>),
    Scrobbled(Result<(), String>),
    Written(Target, Change, Result<(), SourceError>),
    Playlist(PlaylistJob, Box<Result<PlaylistReport, SourceError>>),
}

pub use keys::{Keymap, KeymapError};
pub use login::{Attempt, Connect, Credentials, Entered, Field, Prompt, Refusal};
pub use memory::{About, Memory, QueueMemory};
pub use prompt::read_hidden;
pub use terminal::Screen;

/// Control of the running interface from outside, such as the desktop's.
pub trait Remote {
    /// Requests received since the last call.
    fn actions(&mut self) -> Vec<Action>;
    /// Tells the other side what is going on; called on every loop turn.
    fn publish(&mut self, state: &State);
}

/// Terminal events and the clock that goes with them.
trait Input {
    fn now(&self) -> Instant;
    /// Waits up to `timeout` for an event.
    fn poll(&mut self, timeout: Duration) -> io::Result<bool>;
    fn read(&mut self) -> io::Result<Event>;
    /// Size of a cell in pixels after a change of size, if it can be told;
    /// `known` is the last one.
    fn cell(&self, _known: (u32, u32)) -> Option<(u32, u32)> {
        None
    }
}

/// What the loop remembers from one turn to the next.
struct Pace {
    dirty: bool,
    last_frame: Instant,
    last_tick: Instant,
    shown: Shown,
}

/// The parts of the player that are on screen, and the line being sung.
type Shown = (
    PlayState,
    Option<u64>,
    u64,
    u32,
    Option<(u64, usize)>,
    Option<usize>,
);

/// Executes effects and owns everything with I/O.
struct Shell {
    source: Arc<dyn MusicSource>,
    player: Arc<dyn Player>,
    runtime: Handle,
    state: State,
    replies: (Sender<Reply>, Receiver<Reply>),
    /// Background requests still to answer; keeps the loop responsive.
    pending: usize,
    covers: art::Cache,
    cover_key: Option<String>,
    graphics: cover::Graphics,
    analyser: viz::Analyser,
    hits: ui::Hits,
    /// Room the list last asked for, kept while another one loads.
    list_room: ui::ListRoom,
    last_click: Option<(Position, Instant)>,
    remote: Option<Box<dyn Remote>>,
    scenery: stage::Scenery,
    /// Library requests still to answer.
    fetching: usize,
    /// The server could not be reached the last time.
    offline: bool,
    /// Queue entry the stage last reacted to.
    on_stage: Option<u64>,
    /// Column of the seek bar while it is being dragged.
    dragging: Option<u16>,
    keeper: Option<memory::Keeper>,
    queue_keeper: Option<memory::QueueKeeper>,
    /// A failed scrobble was already told.
    scrobble_warned: bool,
    /// Shown in the settings panel.
    about: About,
    themes: theme::Themes,
    /// The keys in use.
    keys: Keymap,
    /// The command palette, while open.
    palette: Option<palette::Palette>,
    /// The time of the current turn, as told by the input.
    now: Instant,
    started: Instant,
    /// Where the context menu was asked for with the mouse.
    menu_at: Option<Position>,
}

impl Shell {
    fn new(
        source: Arc<dyn MusicSource>,
        player: Arc<dyn Player>,
        runtime: Handle,
        (scenery, warnings): (stage::Scenery, Vec<String>),
        now: Instant,
    ) -> Self {
        let mut state = State::default();
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64);
        state.queue.set_seed(seed.unwrap_or(1));
        state.status = player.status();
        let themes = theme::Themes::default();
        state.themes = themes.names();
        state.scenes = scenery.scene_names();
        state.scene_shown = scenery.scene_shown();
        state.no_favorites = !source.profile().favorites();
        if !warnings.is_empty() {
            update(&mut state, Msg::Notice(warnings.join(" · ")));
        }
        Self {
            scenery,
            fetching: 0,
            offline: false,
            on_stage: None,
            dragging: None,
            source,
            player,
            runtime,
            state,
            replies: mpsc::channel(),
            pending: 0,
            covers: art::Cache::default(),
            cover_key: None,
            graphics: cover::Graphics::default(),
            analyser: viz::Analyser::new(),
            hits: ui::Hits::default(),
            list_room: ui::ListRoom::default(),
            last_click: None,
            remote: None,
            keeper: None,
            queue_keeper: None,
            scrobble_warned: false,
            about: About::default(),
            themes,
            keys: Keymap::default(),
            palette: None,
            now,
            started: now,
            menu_at: None,
        }
    }

    /// Starts from what was remembered, before anything plays.
    fn recall(&mut self, mut memory: Memory) {
        let queue = std::mem::take(&mut memory.queue);
        self.keys = std::mem::take(&mut memory.keys);
        let settings = &memory.settings;
        self.state.apply(settings);
        self.player.set_volume(settings.volume);
        self.player.set_replaygain(settings.replaygain);
        self.scenery
            .pin([settings.character.as_deref(), settings.scene.as_deref()]);
        self.show_scene();
        if memory.still {
            self.state.motion = Motion::Off;
        }
        self.about = memory.about.clone();
        self.themes.add(&memory.themes);
        self.state.themes = self.themes.names();
        let mut warnings = memory.warnings.clone();
        if let Some(name) = &settings.theme
            && name != self.state.theme_name()
        {
            warnings.push(unknown_theme(self.state.lang, name));
        }
        for warning in warnings {
            update(&mut self.state, Msg::Notice(warning));
        }
        self.keeper = Some(memory::Keeper::new(memory));
        // After the settings, which say whether the order is shuffled.
        if let Some(saved) = &queue.saved {
            self.state.restore_queue(saved);
        }
        self.queue_keeper = queue.save.map(|save| {
            memory::QueueKeeper::new(&self.state.queue, self.state.status.position, save)
        });
    }

    fn remember(&mut self, leaving: bool) {
        if let Some(keeper) = &mut self.keeper {
            let settings = self.state.settings(self.scenery.chosen());
            keeper.keep(settings, leaving, self.now);
        }
        if let Some(keeper) = &mut self.queue_keeper {
            let position = self.state.status.position;
            keeper.keep(&self.state.queue, position, leaving, self.now);
        }
    }

    fn dispatch(&mut self, msg: Msg) {
        let motion = self.state.motion;
        for effect in update(&mut self.state, msg) {
            self.execute(effect);
        }
        // Choosing a level replaces the one forced from outside.
        if motion != self.state.motion
            && let Some(keeper) = &mut self.keeper
        {
            keeper.forced = false;
        }
        self.scenery.sync(self.state.gallery.as_mut());
        self.show_scene();
        self.scenery.animate(self.state.motion);
    }

    /// Tells the state which scene the stage draws now.
    fn show_scene(&mut self) {
        self.state.scene_shown = self.scenery.scene_shown();
    }

    fn mood(&self) -> Mood {
        if self.fetching > 0 {
            Mood::Search
        } else if self.offline {
            Mood::Offline
        } else {
            match self.state.status.state {
                PlayState::Paused => Mood::Sleep,
                PlayState::Playing if self.state.singing() => Mood::Sing,
                PlayState::Playing => Mood::Dance,
                PlayState::Loading | PlayState::Stopped => Mood::Idle,
            }
        }
    }

    fn execute(&mut self, effect: Effect) {
        match effect {
            Effect::Fetch(generation, request) => {
                self.source.hide_folders(&self.state.hidden_folders);
                let source = Arc::clone(&self.source);
                let replies = self.replies.0.clone();
                let lang = self.state.lang;
                self.pending += 1;
                // The words come by themselves: nobody is waiting for them.
                let quiet = matches!(request, Request::Lyrics(_));
                self.fetching += usize::from(!quiet);
                self.runtime.spawn(async move {
                    let result = fetch(source.as_ref(), request).await;
                    let lost = matches!(result, Err(SourceError::Network(_)));
                    let result = result.map_err(|e| e.message(lang));
                    let _ = replies.send(Reply::Loaded(generation, result, lost, quiet));
                });
            }
            Effect::Play(token, song) => self.player.play(self.source.track(token, &song)),
            Effect::PrepareNext(next) => {
                let track = next.map(|(token, song)| self.source.track(token, &song));
                self.player.prepare_next(track);
            }
            Effect::Pause => self.player.pause(),
            Effect::Resume => self.player.resume(),
            Effect::Stop => self.player.stop(),
            Effect::Seek(to) => self.player.seek(to),
            Effect::Volume(v) => self.player.set_volume(v),
            Effect::ReplayGain(mode) => self.player.set_replaygain(mode),
            Effect::SelectArt(tab, index) => self.scenery.confirm(tab, index),
            Effect::ShuffleArt => self.scenery.shuffle(),
            Effect::CycleArt(tab) => self.scenery.cycle(tab),
            Effect::Scrobble(id, submission) => self.scrobble(id, submission),
            Effect::Write(target, change) => {
                let source = Arc::clone(&self.source);
                let replies = self.replies.0.clone();
                self.pending += 1;
                self.runtime.spawn(async move {
                    let result = source.mark(&target, change).await;
                    let _ = replies.send(Reply::Written(target, change, result));
                });
            }
            Effect::Playlist(job) => {
                let source = Arc::clone(&self.source);
                let replies = self.replies.0.clone();
                self.pending += 1;
                self.runtime.spawn(async move {
                    let result = source.write_playlist(job.clone()).await;
                    let _ = replies.send(Reply::Playlist(job, Box::new(result)));
                });
            }
        }
    }

    /// Tells the server, if it takes it, without anyone waiting.
    fn scrobble(&mut self, id: SongId, submission: bool) {
        let profile = self.source.profile();
        if !profile.scrobble() || !(submission || profile.now_playing()) {
            return;
        }
        let source = Arc::clone(&self.source);
        let replies = self.replies.0.clone();
        let lang = self.state.lang;
        self.pending += 1;
        self.runtime.spawn(async move {
            let result = source.scrobble(&id, submission).await;
            let _ = replies.send(Reply::Scrobbled(result.map_err(|e| e.message(lang))));
        });
    }

    /// Starts loading the cover of the current song if it is not cached.
    fn want_cover(&mut self) -> bool {
        let song = self.state.queue.current_entry().map(|e| &e.song);
        let cover: Option<CoverId> = song.and_then(|s| s.cover.clone());
        let key = song.map(|s| match (&s.cover, &s.album_id) {
            (Some(c), _) => format!("c:{c}"),
            (None, Some(a)) => format!("a:{a}"),
            (None, None) => format!("s:{}", s.id),
        });
        let changed = key != self.cover_key;
        self.cover_key = key.clone();
        let Some(key) = key else { return changed };
        if self.covers.contains(&key) {
            return changed;
        }
        let Some(cover) = cover else {
            self.covers.put(key.clone(), Some(art::Art::pattern(&key)));
            return true;
        };
        self.covers.put(key.clone(), None);
        let source = Arc::clone(&self.source);
        let replies = self.replies.0.clone();
        self.pending += 1;
        self.runtime.spawn(async move {
            let bytes = source.cover(&cover, art::SIDE).await.ok();
            let decoded = tokio::task::spawn_blocking(move || {
                let art = bytes.and_then(|b| art::Art::decode(&b));
                let art = art.unwrap_or_else(|| art::Art::pattern(&key));
                (key, art)
            });
            if let Ok((key, art)) = decoded.await {
                let _ = replies.send(Reply::Cover(key, Box::new(art)));
            }
        });
        changed
    }

    fn main_loop<B: Backend>(
        mut self,
        terminal: &mut Terminal<B>,
        events: &Receiver<PlayerEvent>,
        input: &mut impl Input,
    ) -> io::Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        let mut pace = self.start(input.now());
        let mut result = Ok(());
        while !self.state.quit && result.is_ok() {
            result = self.turn(terminal, events, input, &mut pace);
        }
        // Also when the terminal failed: the choices are worth keeping.
        self.graphics.clear();
        if let Some(pictures) = &mut self.scenery.pictures {
            pictures.clear(&mut self.graphics.sink.0);
        }
        self.remember(true);
        result
    }

    fn start(&mut self, now: Instant) -> Pace {
        self.tick_clock(now);
        self.dispatch(Msg::Init);
        Pace {
            dirty: true,
            last_frame: now,
            last_tick: now,
            shown: (PlayState::Stopped, None, 0, 0, None, None),
        }
    }

    fn tick_clock(&mut self, now: Instant) {
        self.now = now;
        self.scenery.time = now.saturating_duration_since(self.started);
    }

    /// Lets the time since the last tick pass for toasts and the search.
    fn tick(&mut self, pace: &mut Pace) {
        let elapsed = self.now.saturating_duration_since(pace.last_tick);
        let toasts = self.state.toasts.len();
        let due = self.state.search_due.is_some();
        self.dispatch(Msg::Tick(elapsed));
        pace.last_tick = self.now;
        // The search may just have started.
        pace.dirty |= toasts != self.state.toasts.len() || due != self.state.search_due.is_some();
    }

    /// One turn of the loop: take in what happened, draw, wait for input.
    fn turn<B: Backend>(
        &mut self,
        terminal: &mut Terminal<B>,
        events: &Receiver<PlayerEvent>,
        input: &mut impl Input,
        pace: &mut Pace,
    ) -> io::Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        self.tick_clock(input.now());
        while let Ok(e) = events.try_recv() {
            self.dispatch(Msg::Player(e));
            pace.dirty = true;
        }
        while let Ok(reply) = self.replies.1.try_recv() {
            if !matches!(reply, Reply::Painted(_)) {
                self.pending = self.pending.saturating_sub(1);
            }
            match reply {
                Reply::Painted(encoded) => {
                    if let Some(pictures) = &mut self.scenery.pictures {
                        pictures.done(*encoded);
                    }
                }
                Reply::Loaded(g, result, lost, quiet) => {
                    if !quiet {
                        self.fetching = self.fetching.saturating_sub(1);
                        self.offline = lost;
                    }
                    self.dispatch(Msg::Loaded(g, result));
                }
                Reply::Cover(key, art) => self.covers.put(key, Some(*art)),
                Reply::Encoded(key, size, protocol) => self.graphics.done(&key, size, protocol),
                // Once is enough: the music goes on either way.
                Reply::Scrobbled(Err(why)) if !self.scrobble_warned => {
                    self.scrobble_warned = true;
                    let text = scrobble_failed(self.state.lang, &why);
                    self.dispatch(Msg::Notice(text));
                }
                Reply::Scrobbled(_) => {}
                Reply::Written(target, change, result) => {
                    self.dispatch(Msg::Written(target, change, result));
                }
                Reply::Playlist(job, result) => {
                    self.dispatch(Msg::PlaylistDone(job, *result));
                }
            }
            pace.dirty = true;
        }
        for action in self.remote.as_mut().map_or_else(Vec::new, |r| r.actions()) {
            self.dispatch(Msg::Action(action));
            pace.dirty = true;
        }
        let status = self.player.status();
        self.dispatch(Msg::Status(status));
        if let Some(remote) = &mut self.remote {
            remote.publish(&self.state);
        }
        self.remember(false);
        let now = (
            status.state,
            status.token,
            status.position.as_secs(),
            (status.volume * 100.0) as u32,
            self.player.waveform().map(|w| (w.token, w.known)),
            self.state.lyric_line().or(self.state.sung_line()),
        );
        pace.dirty |= now != pace.shown;
        pace.shown = now;

        self.tick(pace);
        pace.dirty |= self.want_cover();

        let playing = status.state == PlayState::Playing;
        let token = self.state.queue.current_entry().map(|e| e.token);
        if token.is_some() && token != self.on_stage {
            self.on_stage = token;
            self.scenery.shuffle();
            self.show_scene();
            pace.dirty = true;
        }
        let mood = self.mood();
        pace.dirty |= mood != self.scenery.mood;
        self.scenery.mood = mood;
        self.scenery.follow(&self.state.status);

        let sound = playing || self.analyser.active();
        let stage = self.hits.stage;
        let motion = self.state.motion;
        let visualising = self.state.viz != tuisonic_app::Viz::Off && sound;
        let animating = motion != Motion::Off && (stage || visualising);
        let frame = match (stage, motion) {
            (false, _) => FRAME,
            (true, Motion::Reduced) if !visualising => CALM_FRAME,
            (true, _) => STAGE_FRAME,
        };
        // Changes that are not animation do not wait for a slow frame.
        let soonest = frame.min(STAGE_FRAME);
        let elapsed = self.now.saturating_duration_since(pace.last_frame);
        if animating && elapsed >= frame {
            if sound {
                let dt = elapsed.as_secs_f32().min(0.1);
                self.analyser
                    .update(self.player.as_ref(), status.sample_rate, dt);
                self.scenery.audio = self.analyser.audio();
            }
            pace.dirty = true;
        }
        if pace.dirty && (elapsed >= soonest || !animating) {
            self.draw(terminal)?;
            if let Some(job) = self.graphics.job() {
                let replies = self.replies.0.clone();
                self.pending += 1;
                self.runtime.spawn_blocking(move || {
                    let (key, size, protocol) = job.run();
                    let _ = replies.send(Reply::Encoded(key, size, protocol));
                });
            }
            pace.last_frame = input.now();
            pace.dirty = false;
            if let Some(pictures) = &mut self.scenery.pictures {
                for job in pictures.jobs() {
                    let replies = self.replies.0.clone();
                    self.runtime.spawn_blocking(move || {
                        let _ = replies.send(Reply::Painted(Box::new(job.run())));
                    });
                }
                // The last frame has to arrive also when nothing moves on.
                pace.dirty = pictures.stale();
            }
        }
        let painting = self.scenery.pictures.as_ref().is_some_and(|p| p.busy());

        let timeout = if animating {
            let next = if pace.dirty { soonest } else { frame };
            next.saturating_sub(input.now().saturating_duration_since(pace.last_frame))
        } else if motion == Motion::Off && playing && self.pending == 0 && !painting {
            STILL_POLL
        } else if playing || painting || self.pending > 0 || self.state.search_due.is_some() {
            FRAME
        } else {
            IDLE
        };
        if input.poll(timeout)? {
            // Count the wait before a key, or typing would look idle for too long.
            self.tick_clock(input.now());
            self.tick(pace);
            // Drain the backlog so held keys never lag behind.
            loop {
                let event = input.read()?;
                if let (Event::Resize(..), Some(pictures)) = (&event, &mut self.scenery.pictures) {
                    pictures.resized(input.cell(pictures.cell));
                }
                pace.dirty |= self.input(event);
                if self.state.quit || !input.poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Draws the screen, sending the pictures of the stage around it. They go
    /// from this thread and never while ratatui writes, so that nothing mixes.
    fn draw<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> io::Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        let Some(pictures) = &mut self.scenery.pictures else {
            return self.redraw(terminal);
        };
        // The picture and the cells change at once where the terminal can.
        let together = pictures.has_ready();
        let out = &mut self.graphics.sink.0;
        if together {
            out.write_all(b"\x1b[?2026h")?;
        }
        let sent = pictures.send(out);
        let drawn = sent.and_then(|()| self.redraw(terminal));
        let out = &mut self.graphics.sink.0;
        if let Some(pictures) = &mut self.scenery.pictures {
            pictures.sweep(out);
        }
        if together {
            out.write_all(b"\x1b[?2026l")?;
            out.flush()?;
        }
        drawn
    }

    fn redraw<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> io::Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        let before = self.graphics.shown.take();
        let mut hits = self.frame(terminal)?;
        // Sixel and iTerm2 leave remains behind unless everything is repainted.
        if self.graphics.needs_clear() && before.is_some() && before != self.graphics.shown {
            terminal.clear().map_err(io::Error::other)?;
            hits = self.frame(terminal)?;
        }
        self.state.stage_visible = hits.stage && self.state.gallery.is_none();
        self.hits = hits;
        Ok(())
    }

    fn frame<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> io::Result<ui::Hits>
    where
        B::Error: Send + Sync + 'static,
    {
        let token = self.state.status.token;
        let waveform = self.player.waveform().filter(|w| Some(w.token) == token);
        let mut view = ui::View {
            covers: &mut self.covers,
            graphics: &mut self.graphics,
            cover_key: self.cover_key.as_deref(),
            cover_area: None,
            analyser: &self.analyser,
            scenery: &mut self.scenery,
            waveform: waveform.as_deref(),
            about: &self.about,
            theme: self.themes.get(self.state.theme_name()),
            keys: &self.keys,
            palette: self.palette.as_ref(),
            menu_at: self.menu_at,
            list_room: &mut self.list_room,
        };
        let mut hits = ui::Hits::default();
        terminal
            .draw(|f| {
                hits = ui::draw(f, &mut self.state, &mut view);
                if let Some(pictures) = &view.scenery.pictures {
                    pictures.settle(f.buffer_mut());
                }
            })
            .map_err(io::Error::other)?;
        Ok(hits)
    }

    /// Handles a terminal event; returns whether a redraw is needed.
    fn input(&mut self, event: Event) -> bool {
        match event {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                if self.palette.is_some() {
                    return self.palette_key(k);
                }
                if self.state.naming() && !self.state.help {
                    let action = playlists::name_key(k);
                    if let Some(a) = action {
                        self.dispatch(Msg::Action(a));
                    }
                    return action.is_some();
                }
                let action = self.keys.action(k, self.state.typing, self.state.help);
                if let Some(a) = action {
                    self.press(a);
                }
                action.is_some()
            }
            Event::Mouse(m) => self.mouse(m),
            Event::Resize(..) => true,
            // The animations keep running whether or not the window has focus.
            Event::FocusGained | Event::FocusLost => false,
            _ => false,
        }
    }

    /// Does what the key of `action` does.
    fn press(&mut self, mut action: Action) {
        // In the settings panel Space changes the row, as Enter does.
        if let (Some(row), Action::PlayPause) = (self.state.settings_panel, action) {
            action = Action::SettingsActivate(row);
        }
        // Opened with a key, the menu goes next to the cursor.
        if matches!(action, Action::ContextMenu | Action::Rate) && self.state.menu.is_none() {
            self.menu_at = None;
        }
        self.dispatch(Msg::Action(action));
        if action == Action::CommandPalette {
            self.palette = Some(palette::Palette::default());
        }
    }

    /// The commands matching what is typed in the palette.
    fn commands(&self) -> Vec<palette::Entry> {
        let entries = palette::entries(&self.state, &self.keys, &self.scenery, self.hits.stage);
        let query = self.palette.as_ref().map_or("", |p| p.query.as_str());
        palette::matches(entries, query)
    }

    fn palette_key(&mut self, key: KeyEvent) -> bool {
        // Keys that type nothing keep their meaning if they open the palette
        // or quit.
        let shortcut = matches!(key.code, KeyCode::F(_))
            || key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let bound = shortcut
            .then(|| self.keys.action(key, false, false))
            .flatten();
        match bound {
            Some(Action::CommandPalette) => self.palette = None,
            Some(Action::Quit) => self.press(Action::Quit),
            _ => {
                let found = self.commands();
                if let Some(palette) = &mut self.palette {
                    let outcome = palette.key(key, &found);
                    self.finish(outcome);
                }
            }
        }
        true
    }

    /// Closes the palette or runs a command, as the outcome says.
    fn finish(&mut self, outcome: palette::Outcome) {
        match outcome {
            palette::Outcome::Stay => {}
            palette::Outcome::Close => self.palette = None,
            palette::Outcome::Run(action) => {
                self.palette = None;
                self.press(action);
            }
        }
    }

    /// Moves the cursor to what was clicked and opens its menu.
    fn right_click(&mut self, at: Position) -> bool {
        let covered = self.state.settings_panel.is_some()
            || self.state.gallery.is_some()
            || self.state.dialog.is_some()
            || self.state.scan == Some(Scan::Asking);
        if covered {
            return false;
        }
        let row = self.hits.scroll + usize::from(at.y.saturating_sub(self.hits.list.y));
        if self.hits.list.contains(at) {
            if self.hits.below_rows(row) {
                return false;
            }
            if self.state.typing {
                self.dispatch(Msg::Action(Action::SearchBlur));
            }
            self.dispatch(Msg::Action(Action::Select(Focus::List, row)));
            // A header moves the cursor on: that row was not the one clicked.
            let cursor = match self.state.section {
                tuisonic_app::Section::Queue => self.state.queue_cursor,
                _ => self.state.page().map_or(0, |p| p.cursor),
            };
            if cursor != row {
                return true;
            }
        } else if self.hits.now.contains(at) {
            self.dispatch(Msg::Action(Action::Focus(Focus::Now)));
        } else if !self.state.full {
            return false;
        }
        self.menu_at = Some(at);
        self.dispatch(Msg::Action(Action::ContextMenu));
        true
    }

    fn mouse(&mut self, m: MouseEvent) -> bool {
        if self.palette.is_some() {
            let found = self.commands();
            if let Some(palette) = &mut self.palette {
                let outcome = palette.mouse(m, &found, &self.hits);
                self.finish(outcome);
            }
            return !matches!(m.kind, MouseEventKind::Moved);
        }
        if self.state.help {
            return false;
        }
        if self.state.dialog.is_some() {
            let action = playlists::mouse(m, &self.hits);
            if let Some(a) = action {
                self.dispatch(Msg::Action(a));
            }
            return action.is_some();
        }
        if self.state.menu.is_some() {
            let action = menu::mouse(m, &self.hits);
            if let Some(a) = action {
                self.dispatch(Msg::Action(a));
            }
            // A right click outside also opens the menu of what it is on.
            let again = action == Some(Action::MenuClose)
                && m.kind == MouseEventKind::Down(MouseButton::Right);
            if !again {
                return action.is_some();
            }
        }
        if m.kind == MouseEventKind::Down(MouseButton::Right) {
            return self.right_click(Position::new(m.column, m.row));
        }
        let at = Position::new(m.column, m.row);
        // A click anywhere else leaves the search box.
        if self.state.typing
            && matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
            && !self.hits.search.contains(at)
        {
            self.dispatch(Msg::Action(Action::SearchBlur));
        }
        let hits = &self.hits;
        let action = match m.kind {
            _ if self.state.scan == Some(Scan::Asking) => {
                let double = self
                    .last_click
                    .is_some_and(|(p, t)| p == at && self.now - t < DOUBLE_CLICK);
                scan::click(m, at, double, hits)
            }
            _ if self.state.settings_panel.is_some() => panel::click(m, at, hits),
            _ if self.state.gallery.is_some() => {
                gallery_click(m, at, hits, &mut self.last_click, self.now)
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = m.kind == MouseEventKind::ScrollUp;
                if hits.volume.contains(at) {
                    Some(if up {
                        Action::VolumeUp
                    } else {
                        Action::VolumeDown
                    })
                } else if hits.list.contains(at) || hits.lyrics.contains(at) {
                    Some(Action::Scroll(Focus::List, if up { -3 } else { 3 }))
                } else if hits.sidebar.contains(at) {
                    Some(Action::Scroll(Focus::Sidebar, if up { -1 } else { 1 }))
                } else {
                    None
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let double = self
                    .last_click
                    .is_some_and(|(p, t)| p == at && self.now - t < DOUBLE_CLICK);
                self.last_click = (!double).then_some((at, self.now));
                if hits.search.contains(at) {
                    Some(Action::Search)
                } else if let Some(depth) = hits.crumb_at(at) {
                    Some(Action::Crumb(depth))
                } else if hits.progress.contains(at) {
                    self.dragging = Some(at.x);
                    Some(seek_at(hits.progress, at.x))
                } else if hits.shuffle.contains(at) {
                    Some(Action::Shuffle)
                } else if hits.repeat.contains(at) {
                    Some(Action::Repeat)
                } else if hits.previous.contains(at) {
                    Some(Action::Previous)
                } else if hits.play_pause.contains(at) {
                    Some(Action::PlayPause)
                } else if hits.next.contains(at) {
                    Some(Action::Next)
                } else if hits.settings_button.contains(at) {
                    Some(Action::OpenSettings)
                } else if hits.scan.contains(at) {
                    Some(Action::ScanLibrary)
                } else if hits.lyrics_button.contains(at) {
                    Some(Action::Lyrics)
                } else if hits.lyrics.contains(at) {
                    // A line with a time is a place to jump to.
                    let row = usize::from(at.y - hits.lyrics.y);
                    let time = hits.lyric_times.get(row).copied().flatten();
                    time.map(Action::SeekTo)
                } else if hits.list.contains(at) {
                    let row = hits.scroll + usize::from(at.y - hits.list.y);
                    if hits.below_rows(row) {
                        Some(Action::Focus(Focus::List))
                    } else if self.state.switch_at(row) {
                        // A switch takes every click, as in the settings.
                        Some(Action::ToggleRoot(row))
                    } else if double {
                        Some(Action::Enter)
                    } else {
                        Some(Action::Select(Focus::List, row))
                    }
                } else if hits.sidebar.contains(at) {
                    let row = usize::from(at.y - hits.sidebar.y);
                    Some(Action::Select(Focus::Sidebar, row))
                } else if hits.now.contains(at) {
                    Some(if double {
                        Action::Enter
                    } else {
                        Action::Focus(Focus::Now)
                    })
                } else {
                    None
                }
            }
            // Seek only when the pointer reaches another column.
            MouseEventKind::Drag(MouseButton::Left) => match self.dragging {
                Some(column) if column != at.x => {
                    self.dragging = Some(at.x);
                    Some(seek_at(hits.progress, at.x))
                }
                _ => None,
            },
            MouseEventKind::Up(MouseButton::Left) => {
                self.dragging = None;
                None
            }
            _ => None,
        };
        if let Some(a) = action {
            self.dispatch(Msg::Action(a));
        }
        action.is_some()
    }
}

/// Seek to the column `x` of the bar.
fn seek_at(bar: Rect, x: u16) -> Action {
    let column = f32::from(x.saturating_sub(bar.x).min(bar.width));
    Action::SeekRatio(column / f32::from(bar.width.max(1)))
}

/// The mouse while the gallery is open.
fn gallery_click(
    m: MouseEvent,
    at: Position,
    hits: &ui::Hits,
    last_click: &mut Option<(Position, Instant)>,
    now: Instant,
) -> Option<Action> {
    match m.kind {
        MouseEventKind::ScrollUp => Some(Action::Scroll(Focus::List, -1)),
        MouseEventKind::ScrollDown => Some(Action::Scroll(Focus::List, 1)),
        MouseEventKind::Down(MouseButton::Left) => {
            let double = last_click.is_some_and(|(p, t)| p == at && now - t < DOUBLE_CLICK);
            *last_click = (!double).then_some((at, now));
            let row = hits.scroll + usize::from(at.y.saturating_sub(hits.list.y));
            if let Some(tab) = hits.tabs.iter().position(|t| t.contains(at)) {
                Some(Action::GalleryTab(tab))
            } else if !hits.list.contains(at) || hits.below_rows(row) {
                None
            } else if double {
                Some(Action::Enter)
            } else {
                Some(Action::Select(Focus::List, row))
            }
        }
        _ => None,
    }
}

async fn fetch(source: &dyn MusicSource, request: Request) -> Result<Items, SourceError> {
    Ok(match request {
        Request::Artists => Items::Artists(source.artists().await?),
        Request::ArtistAlbums(id) => Items::Albums(source.artist_albums(&id).await?),
        Request::Albums { offset } => Items::Albums(
            source
                .albums(AlbumOrder::ByName, offset, ALBUM_PAGE)
                .await?,
        ),
        Request::AlbumSongs(id) => Items::Songs(source.album_songs(&id).await?),
        Request::PlaylistSongs(id) => Items::Songs(source.playlist_songs(&id).await?),
        Request::Random => Items::Songs(source.random_songs(100).await?),
        Request::Playlists => Items::Playlists(source.playlists().await?),
        Request::Search(q) => {
            let found: SearchResults = source.search(&q).await?;
            Items::Search(found)
        }
        Request::MusicFolders => Items::MusicFolders(source.music_folders().await?),
        Request::StartScan => Items::Scan(source.start_scan().await?),
        Request::ScanStatus => Items::Scan(source.scan_status().await?),
        Request::FolderIndex(id) => {
            Items::Directory(source.folder_index(Some(&id)).await?.grouped())
        }
        Request::FolderRoots { shown, hidden } => {
            Items::Directory(merged_index(source, &shown, &hidden).await?.grouped())
        }
        Request::Directory(id) => Items::Directory(source.directory(&id).await?.grouped()),
        Request::Group(folders) => Items::Directory(group_contents(source, folders).await?),
        Request::FolderSongs(id) => Items::Songs(folder_songs(source, id).await?),
        Request::Lyrics(song) => Items::Lyrics(source.lyrics(&song).await?),
        Request::Favorites => Items::Favorites(source.starred().await?),
    })
}

/// The top level of the shown roots as one. Some servers ignore the root they
/// are asked for, so what they answer for the hidden ones is taken out.
async fn merged_index(
    source: &dyn MusicSource,
    shown: &[MusicFolderId],
    hidden: &[MusicFolderId],
) -> Result<Directory, SourceError> {
    let mut found = Vec::new();
    for id in shown {
        found.push(source.folder_index(Some(id)).await?);
    }
    let mut left_out = Vec::new();
    for id in hidden {
        left_out.push(source.folder_index(Some(id)).await?);
    }
    Ok(Directory::merged(found, &left_out))
}

/// What a group of folders holds, as if it were one folder: the contents of
/// each member, in turn.
async fn group_contents(
    source: &dyn MusicSource,
    folders: Vec<Folder>,
) -> Result<Directory, SourceError> {
    let mut found = Vec::new();
    for folder in folders {
        found.push(source.directory(&folder.id).await?);
    }
    Ok(Directory::joined(found))
}

/// The songs under a folder: its own first, then each subfolder's in order.
async fn folder_songs(source: &dyn MusicSource, id: FolderId) -> Result<Vec<Song>, SourceError> {
    let mut songs = Vec::new();
    let mut pending = vec![id];
    while let Some(id) = pending.pop() {
        let directory = source.directory(&id).await?;
        songs.extend(directory.songs);
        // Reversed, so the first subfolder is taken next.
        pending.extend(directory.folders.into_iter().rev().map(|f| f.id));
    }
    Ok(songs)
}
