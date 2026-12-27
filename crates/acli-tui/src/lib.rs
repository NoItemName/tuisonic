//! Terminal UI: views, widgets, themes and key bindings.

mod art;
mod cover;
mod keys;
mod ui;
mod viz;

use std::{
    io,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use acli_app::{ALBUM_PAGE, Action, Effect, Focus, Items, Msg, Request, State, update};
use acli_domain::{
    AlbumOrder, CoverId, MusicSource, PlayState, Player, PlayerEvent, SearchResults, Song,
    SourceError, Track,
};
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind, MouseButton,
        MouseEvent, MouseEventKind,
    },
    execute,
};
use ratatui::{
    DefaultTerminal,
    layout::{Position, Size},
};
use ratatui_image::protocol::Protocol;
use tokio::runtime::Handle;

const FRAME: Duration = Duration::from_millis(33);
const IDLE: Duration = Duration::from_millis(200);
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Results coming back from background tasks.
enum Reply {
    Loaded(u64, Result<Items, String>),
    Cover(String, Box<art::Art>),
    Encoded(String, Size, Option<Protocol>),
}

/// Control of the running interface from outside, such as the desktop's.
pub trait Remote {
    /// Requests received since the last call.
    fn actions(&mut self) -> Vec<Action>;
    /// Tells the other side what is going on; called on every loop turn.
    fn publish(&mut self, state: &State);
}

/// Runs the interface until the user quits. The terminal is restored on exit,
/// on error and on panic.
pub fn run(
    source: Arc<dyn MusicSource>,
    player: Arc<dyn Player>,
    events: Receiver<PlayerEvent>,
    runtime: Handle,
    remote: Option<Box<dyn Remote>>,
) -> io::Result<()> {
    let mut terminal = ratatui::try_init()?;
    // ratatui restores the screen on panic; mouse capture is ours to undo.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), DisableMouseCapture);
        previous(info);
    }));
    // Before anything reads the terminal: the answer comes on standard input.
    let graphics = cover::Graphics::query();
    let result = execute!(io::stdout(), EnableMouseCapture)
        .and_then(|()| {
            let mut shell = Shell::new(source, player, runtime);
            shell.remote = remote;
            shell.graphics = graphics;
            shell.main_loop(&mut terminal, &events)
        });
    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::try_restore()?;
    result
}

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
    last_click: Option<(Position, Instant)>,
    remote: Option<Box<dyn Remote>>,
}

impl Shell {
    fn new(source: Arc<dyn MusicSource>, player: Arc<dyn Player>, runtime: Handle) -> Self {
        let mut state = State::default();
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64);
        state.queue.set_seed(seed.unwrap_or(1));
        state.status = player.status();
        Self {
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
            last_click: None,
            remote: None,
        }
    }

    fn dispatch(&mut self, msg: Msg) {
        for effect in update(&mut self.state, msg) {
            self.execute(effect);
        }
    }

    fn track(&self, token: u64, song: &Song) -> Track {
        Track { token, url: self.source.stream_url(song), suffix: song.suffix.clone() }
    }

    fn execute(&mut self, effect: Effect) {
        match effect {
            Effect::Fetch(generation, request) => {
                let source = Arc::clone(&self.source);
                let replies = self.replies.0.clone();
                self.pending += 1;
                self.runtime.spawn(async move {
                    let result = fetch(source.as_ref(), request).await;
                    let result = result.map_err(|e| e.to_string());
                    let _ = replies.send(Reply::Loaded(generation, result));
                });
            }
            Effect::Play(token, song) => self.player.play(self.track(token, &song)),
            Effect::PrepareNext(next) => {
                let track = next.map(|(token, song)| self.track(token, &song));
                self.player.prepare_next(track);
            }
            Effect::Pause => self.player.pause(),
            Effect::Resume => self.player.resume(),
            Effect::Stop => self.player.stop(),
            Effect::Seek(to) => self.player.seek(to),
            Effect::Volume(v) => self.player.set_volume(v),
        }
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

    fn main_loop(
        mut self,
        terminal: &mut DefaultTerminal,
        events: &Receiver<PlayerEvent>,
    ) -> io::Result<()> {
        self.dispatch(Msg::Init);
        let mut dirty = true;
        let mut last_frame = Instant::now();
        let mut last_tick = Instant::now();
        let mut shown = (PlayState::Stopped, None, 0, 0);
        while !self.state.quit {
            while let Ok(e) = events.try_recv() {
                self.dispatch(Msg::Player(e));
                dirty = true;
            }
            while let Ok(reply) = self.replies.1.try_recv() {
                self.pending = self.pending.saturating_sub(1);
                match reply {
                    Reply::Loaded(g, result) => self.dispatch(Msg::Loaded(g, result)),
                    Reply::Cover(key, art) => self.covers.put(key, Some(*art)),
                    Reply::Encoded(key, size, protocol) => self.graphics.done(&key, size, protocol),
                }
                dirty = true;
            }
            for action in self.remote.as_mut().map_or_else(Vec::new, |r| r.actions()) {
                self.dispatch(Msg::Action(action));
                dirty = true;
            }
            let status = self.player.status();
            self.dispatch(Msg::Status(status));
            if let Some(remote) = &mut self.remote {
                remote.publish(&self.state);
            }
            let now = (
                status.state,
                status.token,
                status.position.as_secs(),
                (status.volume * 100.0) as u32,
            );
            dirty |= now != shown;
            shown = now;

            let toasts = self.state.toasts.len();
            let due = self.state.search_due.is_some();
            self.dispatch(Msg::Tick(last_tick.elapsed()));
            last_tick = Instant::now();
            dirty |= toasts != self.state.toasts.len();
            // The search may just have started.
            dirty |= due != self.state.search_due.is_some();
            dirty |= self.want_cover();

            let playing = status.state == PlayState::Playing;
            let animating = self.state.viz != acli_app::Viz::Off
                && (playing || self.analyser.active());
            let elapsed = last_frame.elapsed();
            if animating && elapsed >= FRAME {
                let dt = elapsed.as_secs_f32().min(0.1);
                self.analyser.update(self.player.as_ref(), status.sample_rate, dt);
                dirty = true;
            }
            if dirty && (elapsed >= FRAME || !animating) {
                self.draw(terminal)?;
                if let Some(job) = self.graphics.job() {
                    let replies = self.replies.0.clone();
                    self.pending += 1;
                    self.runtime.spawn_blocking(move || {
                        let (key, size, protocol) = job.run();
                        let _ = replies.send(Reply::Encoded(key, size, protocol));
                    });
                }
                last_frame = Instant::now();
                dirty = false;
            }

            let timeout = if animating {
                FRAME.saturating_sub(last_frame.elapsed())
            } else if playing || self.pending > 0 || self.state.search_due.is_some() {
                FRAME
            } else {
                IDLE
            };
            if event::poll(timeout)? {
                // Count the wait before a key, or typing would look idle for too long.
                let toasts = self.state.toasts.len();
                self.dispatch(Msg::Tick(last_tick.elapsed()));
                last_tick = Instant::now();
                dirty |= toasts != self.state.toasts.len();
                // Drain the backlog so held keys never lag behind.
                loop {
                    dirty |= self.input(event::read()?);
                    if self.state.quit || !event::poll(Duration::ZERO)? {
                        break;
                    }
                }
            }
        }
        self.graphics.clear();
        Ok(())
    }

    fn draw(&mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        let before = self.graphics.shown.take();
        let mut hits = self.frame(terminal)?;
        // Sixel and iTerm2 leave remains behind unless everything is repainted.
        if self.graphics.needs_clear() && before.is_some() && before != self.graphics.shown {
            terminal.clear()?;
            hits = self.frame(terminal)?;
        }
        self.hits = hits;
        Ok(())
    }

    fn frame(&mut self, terminal: &mut DefaultTerminal) -> io::Result<ui::Hits> {
        let mut view = ui::View {
            covers: &mut self.covers,
            graphics: &mut self.graphics,
            cover_key: self.cover_key.as_deref(),
            cover_area: None,
            analyser: &self.analyser,
        };
        let mut hits = ui::Hits::default();
        terminal.draw(|f| hits = ui::draw(f, &mut self.state, &mut view))?;
        Ok(hits)
    }

    /// Handles a terminal event; returns whether a redraw is needed.
    fn input(&mut self, event: Event) -> bool {
        match event {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let action = keys::action(k, self.state.typing, self.state.help);
                if let Some(a) = action {
                    self.dispatch(Msg::Action(a));
                }
                action.is_some()
            }
            Event::Mouse(m) => self.mouse(m),
            Event::Resize(..) => true,
            _ => false,
        }
    }

    fn mouse(&mut self, m: MouseEvent) -> bool {
        if self.state.help {
            return false;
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
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = m.kind == MouseEventKind::ScrollUp;
                if hits.volume.contains(at) {
                    Some(if up { Action::VolumeUp } else { Action::VolumeDown })
                } else if hits.list.contains(at) {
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
                    .is_some_and(|(p, t)| p == at && t.elapsed() < DOUBLE_CLICK);
                self.last_click = (!double).then(|| (at, Instant::now()));
                if hits.search.contains(at) {
                    Some(Action::Search)
                } else if hits.progress.contains(at) {
                    let x = f32::from(at.x - hits.progress.x);
                    Some(Action::SeekRatio(x / f32::from(hits.progress.width.max(1))))
                } else if hits.list.contains(at) {
                    let row = hits.scroll + usize::from(at.y - hits.list.y);
                    if double {
                        Some(Action::Enter)
                    } else {
                        Some(Action::Select(Focus::List, row))
                    }
                } else if hits.sidebar.contains(at) {
                    let row = usize::from(at.y - hits.sidebar.y);
                    Some(Action::Select(Focus::Sidebar, row))
                } else if hits.now.contains(at) {
                    Some(if double { Action::Enter } else { Action::Focus(Focus::Now) })
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(a) = action {
            self.dispatch(Msg::Action(a));
        }
        action.is_some()
    }
}

async fn fetch(source: &dyn MusicSource, request: Request) -> Result<Items, SourceError> {
    Ok(match request {
        Request::Artists => Items::Artists(source.artists().await?),
        Request::ArtistAlbums(id) => Items::Albums(source.artist_albums(&id).await?),
        Request::Albums { offset } => {
            Items::Albums(source.albums(AlbumOrder::ByName, offset, ALBUM_PAGE).await?)
        }
        Request::AlbumSongs(id) => Items::Songs(source.album_songs(&id).await?),
        Request::PlaylistSongs(id) => Items::Songs(source.playlist_songs(&id).await?),
        Request::Random => Items::Songs(source.random_songs(100).await?),
        Request::Playlists => Items::Playlists(source.playlists().await?),
        Request::Search(q) => {
            let found: SearchResults = source.search(&q).await?;
            Items::Search(found)
        }
    })
}
