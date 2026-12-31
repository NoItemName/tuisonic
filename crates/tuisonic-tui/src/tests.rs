//! The interface on an in-memory terminal, with a scripted keyboard, mouse and
//! clock, and a fake library and player.

mod covers;
mod marks;
mod mouse;
mod palette;
mod pictures;
mod playlists;
mod render;
mod scan;
mod session;
mod shell;

use std::{
    collections::{HashMap, VecDeque},
    io::Cursor,
    sync::{Mutex, MutexGuard},
};

use async_trait::async_trait;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, buffer::Buffer};
use tokio::sync::Semaphore;
use tuisonic_domain::{
    Album, AlbumId, Artist, ArtistId, Change, Directory, Folder, FolderId, Lyrics, MusicFolder,
    MusicFolderId, PlayerStatus, Playlist, PlaylistId, PlaylistJob, PlaylistNow, PlaylistReport,
    PlaylistResult, ScanStatus, SecretUrl, ServerProfile, SongId, Starred, Target, Track, Waveform,
};

use super::*;

/// Marker that must never leave the player.
pub(crate) const SECRET: &str = "stream?p=sesame";

pub(crate) fn song(n: u32) -> Song {
    Song {
        id: SongId(format!("s{n}")),
        title: format!("Tema {n:02}"),
        artist: Some("Banda".into()),
        album: Some("Disco".into()),
        album_id: Some(AlbumId("al0".into())),
        cover: None,
        track: Some(n),
        disc: Some(1),
        year: Some(1999),
        duration: Some(Duration::from_secs(200)),
        suffix: Some("flac".into()),
        bit_rate: Some(912),
        replay_gain: Default::default(),
        artist_id: None,
        mark: Default::default(),
    }
}

pub(crate) fn album(i: u32) -> Album {
    Album {
        id: AlbumId(format!("al{i}")),
        name: format!("Disco {i:04}"),
        artist: Some("Banda".into()),
        artist_id: None,
        cover: None,
        song_count: Some(3),
        duration: None,
        year: Some(2000),
        genre: None,
        mark: Default::default(),
    }
}

/// What the fake server holds and how it behaves.
pub(crate) struct Catalogue {
    pub(crate) artists: u32,
    pub(crate) albums: u32,
    pub(crate) songs: Vec<Song>,
    pub(crate) covers: HashMap<String, Vec<u8>>,
    /// Every request answers with this error while set.
    pub(crate) error: Option<SourceError>,
    /// Number of music folders.
    pub(crate) roots: u32,
    /// Directories with contents of their own; any other one holds `songs`.
    pub(crate) tree: HashMap<String, Directory>,
    /// Answers to the scan requests, in order.
    pub(crate) scan: VecDeque<Result<ScanStatus, SourceError>>,
    /// The words of every song.
    pub(crate) lyrics: Option<Lyrics>,
    /// What the server said about itself.
    pub(crate) profile: ServerProfile,
    pub(crate) starred: Starred,
}

pub(crate) struct Library {
    pub(crate) catalogue: Mutex<Catalogue>,
    /// Requests received, in order.
    pub(crate) log: Mutex<Vec<String>>,
    /// Queries starting with "slow" wait for a permit here.
    pub(crate) gate: Semaphore,
}

impl Library {
    pub(crate) fn set(&self) -> MutexGuard<'_, Catalogue> {
        self.catalogue.lock().unwrap()
    }

    pub(crate) fn asked(&self, request: &str) -> usize {
        let log = self.log.lock().unwrap();
        log.iter().filter(|r| r.starts_with(request)).count()
    }

    /// The next scripted answer to a scan request; still scanning without one.
    fn scripted(&self, request: &str) -> Result<ScanStatus, SourceError> {
        self.log.lock().unwrap().push(request.into());
        let next = self.set().scan.pop_front();
        next.unwrap_or(Ok(ScanStatus {
            scanning: true,
            count: 0,
        }))
    }

    fn answer<T>(
        &self,
        request: String,
        f: impl FnOnce(&Catalogue) -> T,
    ) -> Result<T, SourceError> {
        self.log.lock().unwrap().push(request);
        let c = self.set();
        match &c.error {
            Some(e) => Err(e.clone()),
            None => Ok(f(&c)),
        }
    }
}

#[async_trait]
impl MusicSource for Library {
    async fn ping(&self) -> Result<(), SourceError> {
        Ok(())
    }
    fn profile(&self) -> ServerProfile {
        self.set().profile.clone()
    }
    async fn mark(&self, target: &Target, change: Change) -> Result<(), SourceError> {
        self.answer(format!("mark {target:?} {change:?}"), |_| ())
    }
    async fn starred(&self) -> Result<Starred, SourceError> {
        self.answer("starred".into(), |c| c.starred.clone())
    }
    async fn scrobble(&self, id: &SongId, submission: bool) -> Result<(), SourceError> {
        self.answer(format!("scrobble {id} {submission}"), |_| ())
    }
    async fn lyrics(&self, song: &Song) -> Result<Option<Lyrics>, SourceError> {
        self.answer(format!("lyrics {}", song.id), |c| c.lyrics.clone())
    }
    fn hide_folders(&self, hidden: &std::collections::BTreeSet<String>) {
        for id in hidden {
            self.log.lock().unwrap().push(format!("hide {id}"));
        }
    }
    async fn start_scan(&self) -> Result<ScanStatus, SourceError> {
        self.scripted("start scan")
    }
    async fn scan_status(&self) -> Result<ScanStatus, SourceError> {
        self.scripted("scan status")
    }
    async fn artists(&self) -> Result<Vec<Artist>, SourceError> {
        self.answer("artists".into(), |c| {
            (0..c.artists)
                .map(|i| Artist {
                    id: ArtistId(format!("ar{i}")),
                    name: format!("Artista {i:04}"),
                    album_count: Some(2),
                    mark: Default::default(),
                })
                .collect()
        })
    }
    async fn artist_albums(&self, id: &ArtistId) -> Result<Vec<Album>, SourceError> {
        self.answer(format!("artist {id}"), |_| vec![album(0), album(1)])
    }
    async fn albums(
        &self,
        _: AlbumOrder,
        offset: u32,
        size: u32,
    ) -> Result<Vec<Album>, SourceError> {
        self.answer(format!("albums {offset}"), |c| {
            (offset..c.albums.min(offset + size)).map(album).collect()
        })
    }
    async fn album_songs(&self, id: &AlbumId) -> Result<Vec<Song>, SourceError> {
        self.answer(format!("album {id}"), |c| c.songs.clone())
    }
    async fn search(&self, query: &str) -> Result<SearchResults, SourceError> {
        if query.starts_with("slow") {
            self.gate.acquire().await.unwrap().forget();
        }
        self.answer(format!("search {query}"), |c| {
            if query.starts_with("none") {
                return SearchResults::default();
            }
            SearchResults {
                artists: Vec::new(),
                albums: vec![album(7)],
                songs: c
                    .songs
                    .iter()
                    .map(|s| Song {
                        title: format!("{} de {query}", s.title),
                        ..s.clone()
                    })
                    .collect(),
            }
        })
    }
    async fn random_songs(&self, _: u32) -> Result<Vec<Song>, SourceError> {
        self.answer("random".into(), |c| c.songs.clone())
    }
    async fn playlists(&self) -> Result<Vec<Playlist>, SourceError> {
        self.answer("playlists".into(), |_| {
            vec![Playlist {
                id: PlaylistId("pl0".into()),
                name: "Domingo".into(),
                song_count: Some(3),
                read_only: false,
            }]
        })
    }
    async fn playlist_songs(&self, id: &PlaylistId) -> Result<Vec<Song>, SourceError> {
        self.answer(format!("playlist {id}"), |c| c.songs.clone())
    }
    async fn write_playlist(&self, job: PlaylistJob) -> Result<PlaylistReport, SourceError> {
        let asked = match &job {
            PlaylistJob::Create { name, songs } => format!("create {name} {}", songs.len()),
            PlaylistJob::Edit { edit, .. } => format!("write {edit:?}"),
        };
        self.answer(asked, |c| PlaylistReport {
            result: PlaylistResult::Done,
            now: PlaylistNow::Holds {
                playlist: Playlist {
                    id: PlaylistId("pl0".into()),
                    name: "Domingo".into(),
                    song_count: Some(c.songs.len() as u32),
                    read_only: false,
                },
                songs: c.songs.clone(),
            },
        })
    }
    async fn cover(&self, id: &CoverId, _: u32) -> Result<Vec<u8>, SourceError> {
        let found = self.answer(format!("cover {id}"), |c| {
            c.covers.get(id.as_str()).cloned()
        })?;
        found.ok_or(SourceError::NotFound)
    }
    async fn music_folders(&self) -> Result<Vec<MusicFolder>, SourceError> {
        self.answer("folders".into(), |c| {
            (0..c.roots)
                .map(|i| MusicFolder {
                    id: MusicFolderId(format!("m{i}")),
                    name: "Música".into(),
                })
                .collect()
        })
    }
    async fn folder_index(&self, root: Option<&MusicFolderId>) -> Result<Directory, SourceError> {
        let root = root.map_or("", MusicFolderId::as_str);
        // A root with no contents of its own in `tree` answers as every other.
        self.answer(format!("index {root}"), |c| {
            let own = c.tree.get(&format!("root {root}")).cloned();
            own.unwrap_or_else(|| Directory {
                folders: vec![Folder {
                    id: FolderId("d0".into()),
                    name: "Carpeta".into(),
                    artist: None,
                    cover: None,
                    mark: Default::default(),
                }],
                ..Default::default()
            })
        })
    }
    async fn directory(&self, id: &FolderId) -> Result<Directory, SourceError> {
        self.answer(format!("directory {id}"), |c| {
            c.tree
                .get(id.as_str())
                .cloned()
                .unwrap_or_else(|| Directory {
                    folders: Vec::new(),
                    songs: c.songs.clone(),
                    ..Default::default()
                })
        })
    }
    fn stream_url(&self, song: &Song) -> SecretUrl {
        SecretUrl::new(format!("http://music.invalid/{SECRET}&id={}", song.id))
    }
}

#[derive(Default)]
pub(crate) struct Deck {
    pub(crate) status: PlayerStatus,
    pub(crate) log: Vec<String>,
    pub(crate) wave: Option<Arc<Waveform>>,
    /// Frequency and amplitude of the tone being heard.
    pub(crate) tone: Option<(f32, f32)>,
}

#[derive(Default)]
pub(crate) struct Fake(pub(crate) Mutex<Deck>);

impl Fake {
    pub(crate) fn deck(&self) -> MutexGuard<'_, Deck> {
        self.0.lock().unwrap()
    }

    pub(crate) fn count(&self, call: &str) -> usize {
        self.deck()
            .log
            .iter()
            .filter(|c| c.starts_with(call))
            .count()
    }
}

impl Player for Fake {
    fn play(&self, track: Track) {
        let mut d = self.deck();
        d.log.push(format!("play {}", track.token));
        d.status.state = PlayState::Playing;
        d.status.token = Some(track.token);
        d.status.position = Duration::ZERO;
        d.status.duration = Some(Duration::from_secs(200));
    }
    fn prepare_next(&self, track: Option<Track>) {
        let next = track.map(|t| t.token);
        self.deck().log.push(format!("next {next:?}"));
    }
    fn pause(&self) {
        let mut d = self.deck();
        d.log.push("pause".into());
        d.status.state = PlayState::Paused;
    }
    fn resume(&self) {
        let mut d = self.deck();
        d.log.push("resume".into());
        d.status.state = PlayState::Playing;
    }
    fn stop(&self) {
        let mut d = self.deck();
        d.log.push("stop".into());
        d.status.state = PlayState::Stopped;
        d.status.token = None;
        d.status.position = Duration::ZERO;
        d.status.duration = None;
    }
    fn seek(&self, position: Duration) {
        let mut d = self.deck();
        d.log.push(format!("seek {}", position.as_secs()));
        d.status.position = position;
    }
    fn set_volume(&self, volume: f32) {
        let mut d = self.deck();
        d.log.push(format!("volume {volume:.2}"));
        d.status.volume = volume;
    }
    fn set_replaygain(&self, mode: tuisonic_domain::GainMode) {
        self.deck().log.push(format!("replaygain {}", mode.name()));
    }
    fn status(&self) -> PlayerStatus {
        self.deck().status
    }
    fn samples(&self, out: &mut [f32]) {
        let d = self.deck();
        out.fill(0.0);
        if let (Some((frequency, amplitude)), PlayState::Playing) = (d.tone, d.status.state) {
            let rate = d.status.sample_rate.max(1) as f32;
            for (i, s) in out.iter_mut().enumerate() {
                *s = amplitude * (std::f32::consts::TAU * frequency * i as f32 / rate).sin();
            }
        }
    }
    fn waveform(&self) -> Option<Arc<Waveform>> {
        self.deck().wave.clone()
    }
}

/// Scripted events and a clock that only moves while waiting.
pub(crate) struct Script {
    pub(crate) now: Instant,
    pub(crate) events: VecDeque<Event>,
}

impl Input for Script {
    fn now(&self) -> Instant {
        self.now
    }
    fn poll(&mut self, timeout: Duration) -> io::Result<bool> {
        if self.events.is_empty() {
            self.now += timeout;
        }
        Ok(!self.events.is_empty())
    }
    fn read(&mut self) -> io::Result<Event> {
        self.events
            .pop_front()
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }
}

/// The whole interface in memory.
pub(crate) struct Ui {
    pub(crate) shell: Shell,
    pub(crate) terminal: Terminal<TestBackend>,
    pub(crate) script: Script,
    pub(crate) events: Sender<PlayerEvent>,
    received: Receiver<PlayerEvent>,
    pace: Option<Pace>,
    pub(crate) library: Arc<Library>,
    pub(crate) player: Arc<Fake>,
    _runtime: tokio::runtime::Runtime,
}

impl Ui {
    /// Built but not started, so that memory or graphics can be set first.
    pub(crate) fn unstarted(width: u16, height: u16) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let library = Arc::new(Library {
            catalogue: Mutex::new(Catalogue {
                artists: 3,
                albums: 3,
                songs: (1..=3).map(song).collect(),
                covers: HashMap::new(),
                error: None,
                roots: 1,
                tree: HashMap::new(),
                scan: VecDeque::new(),
                lyrics: None,
                profile: ServerProfile::default(),
                starred: Starred::default(),
            }),
            log: Mutex::default(),
            gate: Semaphore::new(0),
        });
        let player = Arc::new(Fake::default());
        {
            let mut d = player.deck();
            d.status.volume = 0.5;
            d.status.sample_rate = 44_100;
        }
        let script = Script {
            now: Instant::now(),
            events: VecDeque::new(),
        };
        let shell = Shell::new(
            library.clone(),
            player.clone(),
            runtime.handle().clone(),
            stage::Scenery::load(None, tuisonic_domain::Lang::Es),
            script.now,
        );
        let (events, received) = mpsc::channel();
        Self {
            shell,
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            script,
            events,
            received,
            pace: None,
            library,
            player,
            _runtime: runtime,
        }
    }

    pub(crate) fn start(&mut self) {
        self.pace = Some(self.shell.start(self.script.now));
        self.settle();
    }

    pub(crate) fn new(width: u16, height: u16) -> Self {
        let mut ui = Self::unstarted(width, height);
        ui.start();
        ui
    }

    pub(crate) fn turn(&mut self) {
        let pace = self.pace.as_mut().expect("started");
        self.shell
            .turn(&mut self.terminal, &self.received, &mut self.script, pace)
            .unwrap();
    }

    /// Lets `time` pass on the fake clock.
    pub(crate) fn run(&mut self, time: Duration) {
        let end = self.script.now + time;
        while self.script.now < end {
            self.turn();
        }
    }

    pub(crate) fn ms(&mut self, ms: u64) {
        self.run(Duration::from_millis(ms));
    }

    /// Waits for the background work to finish, then draws.
    pub(crate) fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.turn();
            if self.shell.pending == 0 && self.script.events.is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "background work never finished");
            std::thread::sleep(Duration::from_millis(1));
        }
        self.ms(200);
    }

    pub(crate) fn send(&mut self, event: Event) {
        self.script.events.push_back(event);
        self.turn();
        self.ms(60);
    }

    pub(crate) fn key(&mut self, code: KeyCode) {
        self.send(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    /// Text arriving all at once, drawn a single time.
    pub(crate) fn paste(&mut self, text: &str) {
        for c in text.chars() {
            let key = KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
            self.script.events.push_back(Event::Key(key));
        }
        self.turn();
        self.ms(60);
    }

    /// Types a key per character, then waits for what it caused.
    pub(crate) fn keys(&mut self, keys: &str) {
        for c in keys.chars() {
            self.key(KeyCode::Char(c));
        }
        self.settle();
    }

    pub(crate) fn enter(&mut self) {
        self.key(KeyCode::Enter);
        self.settle();
    }

    /// Queues the random songs and plays the first one.
    pub(crate) fn play(&mut self) {
        self.keys("3");
        self.enter();
    }

    pub(crate) fn buffer(&self) -> &Buffer {
        self.terminal.backend().buffer()
    }

    pub(crate) fn line(&self, y: u16) -> String {
        row_text(self.buffer(), y, 0, self.buffer().area.width)
    }

    pub(crate) fn screen(&self) -> String {
        (0..self.buffer().area.height)
            .map(|y| self.line(y) + "\n")
            .collect()
    }

    pub(crate) fn text_in(&self, area: Rect) -> String {
        (area.top()..area.bottom())
            .map(|y| row_text(self.buffer(), y, area.left(), area.right()) + "\n")
            .collect()
    }

    pub(crate) fn line_of(&self, text: &str) -> u16 {
        self.find(text).y
    }

    /// Cell where `text` starts.
    pub(crate) fn find(&self, text: &str) -> Position {
        let area = self.buffer().area;
        for y in 0..area.height {
            for x in 0..area.width {
                if row_text(self.buffer(), y, x, area.width).starts_with(text) {
                    return Position::new(x, y);
                }
            }
        }
        panic!("no {text:?} on screen:\n{}", self.screen());
    }
}

/// The text of part of a row, as a terminal would show it.
pub(crate) fn row_text(buffer: &Buffer, y: u16, from: u16, to: u16) -> String {
    let mut out = String::new();
    let mut skip = 0;
    for x in from..to {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let symbol = buffer[(x, y)].symbol();
        skip = Line::raw(symbol).width().saturating_sub(1);
        out.push_str(symbol);
    }
    out
}

use ratatui::text::Line;

/// A square PNG of one colour.
pub(crate) fn png(side: u32, colour: [u8; 3]) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(side, side, image::Rgb(colour));
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}
