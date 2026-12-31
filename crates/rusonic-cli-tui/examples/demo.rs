//! The interface against a fake library and a fake player, with no server.

use std::{
    io::Cursor,
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use rusonic_cli_domain::*;

struct Library;

fn album(i: u32) -> Album {
    Album {
        id: AlbumId(format!("al{i}")),
        name: format!("Disco {i:03}"),
        artist: Some(format!("Artista {:04}", i % 3000)),
        artist_id: Some(ArtistId(format!("ar{}", i % 3000))),
        // Every third album has no cover, to show the generated pattern.
        cover: (!i.is_multiple_of(3)).then(|| CoverId(format!("{i}"))),
        song_count: Some(9),
        duration: Some(Duration::from_secs(9 * 200)),
        year: Some(1970 + i % 55),
        genre: None,
        mark: Default::default(),
    }
}

fn song(a: &Album, n: u32) -> Song {
    Song {
        id: SongId(format!("{}-{n}", a.id)),
        title: format!("Tema {n} de {}", a.name),
        artist: a.artist.clone(),
        album: Some(a.name.clone()),
        album_id: Some(a.id.clone()),
        cover: a.cover.clone(),
        track: Some(n),
        disc: Some(1),
        year: a.year,
        duration: Some(Duration::from_secs(u64::from(150 + n * 17))),
        suffix: Some("flac".into()),
        bit_rate: Some(912),
        replay_gain: Default::default(),
        artist_id: a.artist_id.clone(),
        mark: Default::default(),
    }
}

fn songs(a: &Album) -> Vec<Song> {
    (1..=9).map(|n| song(a, n)).collect()
}

fn number(id: &str) -> u32 {
    id.trim_start_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .unwrap_or(0)
}

#[async_trait]
impl MusicSource for Library {
    async fn ping(&self) -> Result<(), SourceError> {
        Ok(())
    }
    async fn artists(&self) -> Result<Vec<Artist>, SourceError> {
        Ok((0..3000)
            .map(|i| Artist {
                id: ArtistId(format!("ar{i}")),
                name: format!("Artista {i:04}"),
                album_count: Some(u32::from(i < 500)),
                mark: Default::default(),
            })
            .collect())
    }
    async fn artist_albums(&self, id: &ArtistId) -> Result<Vec<Album>, SourceError> {
        let i = number(id.as_str());
        Ok(if i < 500 { vec![album(i)] } else { Vec::new() })
    }
    async fn albums(
        &self,
        _: AlbumOrder,
        offset: u32,
        size: u32,
    ) -> Result<Vec<Album>, SourceError> {
        Ok((offset..500.min(offset + size)).map(album).collect())
    }
    async fn album_songs(&self, id: &AlbumId) -> Result<Vec<Song>, SourceError> {
        Ok(songs(&album(number(id.as_str()))))
    }
    async fn search(&self, query: &str) -> Result<SearchResults, SourceError> {
        let q = query.to_lowercase();
        let albums: Vec<Album> = (0..500)
            .map(album)
            .filter(|a| a.name.to_lowercase().contains(&q))
            .take(5)
            .collect();
        Ok(SearchResults {
            artists: self
                .artists()
                .await?
                .into_iter()
                .filter(|a| a.name.to_lowercase().contains(&q))
                .take(5)
                .collect(),
            songs: albums.iter().flat_map(songs).take(20).collect(),
            albums,
        })
    }
    async fn random_songs(&self, size: u32) -> Result<Vec<Song>, SourceError> {
        Ok((0..size)
            .map(|i| song(&album(i * 37 % 500), 1 + i % 9))
            .collect())
    }
    async fn playlists(&self) -> Result<Vec<Playlist>, SourceError> {
        Ok(["Para trabajar", "Domingo"]
            .iter()
            .enumerate()
            .map(|(i, name)| Playlist {
                id: PlaylistId(format!("pl{i}")),
                name: (*name).into(),
                song_count: Some(9),
                read_only: false,
            })
            .collect())
    }
    async fn playlist_songs(&self, id: &PlaylistId) -> Result<Vec<Song>, SourceError> {
        Ok(songs(&album(number(id.as_str()) + 1)))
    }
    async fn cover(&self, id: &CoverId, _: u32) -> Result<Vec<u8>, SourceError> {
        let seed = number(id.as_str()) as i64;
        let img = image::RgbImage::from_fn(128, 128, |x, y| {
            let (dx, dy) = (i64::from(x) - 64, i64::from(y) - 50);
            if dx * dx + dy * dy < 900 {
                image::Rgb([250, (120 + seed * 40 % 130) as u8, 60])
            } else if y > 84 + (x / 6) % 12 {
                image::Rgb([30, (60 + seed * 23 % 90) as u8, 80])
            } else {
                image::Rgb([(seed * 61 % 120) as u8, 50, (90 + y) as u8])
            }
        });
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png)
            .map_err(|e| SourceError::Decode(e.to_string().into()))?;
        Ok(png.into_inner())
    }
    fn stream_url(&self, song: &Song) -> SecretUrl {
        // The fake player reads the duration back from the URL.
        let secs = song.duration.unwrap_or_default().as_secs();
        SecretUrl::new(format!("demo:{secs}"))
    }
}

#[derive(Default)]
struct Deck {
    state: PlayState,
    track: Option<Track>,
    next: Option<Track>,
    position: Duration,
    since: Option<Instant>,
    loaded: Option<Instant>,
    volume: f32,
}

impl Deck {
    fn now(&self) -> Duration {
        self.position + self.since.map_or(Duration::ZERO, |s| s.elapsed())
    }

    fn start(&mut self, track: Track) {
        self.track = Some(track);
        self.position = Duration::ZERO;
        self.since = Some(Instant::now());
        self.loaded = Some(Instant::now());
        self.state = PlayState::Playing;
    }

    fn length(&self) -> Duration {
        let url = self.track.as_ref().map_or("", |t| t.url.expose());
        Duration::from_secs(url.trim_start_matches("demo:").parse().unwrap_or(180))
    }
}

struct FakePlayer {
    deck: Mutex<Deck>,
    events: mpsc::Sender<PlayerEvent>,
    started: Instant,
}

impl FakePlayer {
    fn deck(&self) -> MutexGuard<'_, Deck> {
        self.deck.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Player for FakePlayer {
    fn play(&self, track: Track) {
        let _ = self.events.send(PlayerEvent::Started(track.token));
        self.deck().start(track);
    }
    fn prepare_next(&self, track: Option<Track>) {
        self.deck().next = track;
    }
    fn pause(&self) {
        let mut d = self.deck();
        d.position = d.now();
        d.since = None;
        d.state = PlayState::Paused;
    }
    fn resume(&self) {
        let mut d = self.deck();
        d.since = Some(Instant::now());
        d.state = PlayState::Playing;
    }
    fn stop(&self) {
        let mut d = self.deck();
        *d = Deck {
            volume: d.volume,
            ..Deck::default()
        };
    }
    fn seek(&self, position: Duration) {
        let mut d = self.deck();
        d.position = position;
        d.since = d.since.map(|_| Instant::now());
    }
    fn set_volume(&self, volume: f32) {
        self.deck().volume = volume.clamp(0.0, 1.0);
    }
    fn status(&self) -> PlayerStatus {
        let mut d = self.deck();
        if d.track.is_some() && d.now() >= d.length() {
            let ended = d.track.take().map(|t| t.token);
            match d.next.take() {
                Some(next) => {
                    let _ = self.events.send(PlayerEvent::Started(next.token));
                    d.start(next);
                }
                None => {
                    if let Some(token) = ended {
                        let _ = self.events.send(PlayerEvent::Finished(token));
                    }
                    d.state = PlayState::Stopped;
                    d.since = None;
                    d.position = Duration::ZERO;
                }
            }
        }
        PlayerStatus {
            state: d.state,
            token: d.track.as_ref().map(|t| t.token),
            position: d.now(),
            duration: d.track.as_ref().map(|_| d.length()),
            volume: d.volume,
            sample_rate: 44_100,
        }
    }
    fn waveform(&self) -> Option<Arc<Waveform>> {
        let d = self.deck();
        let token = d.track.as_ref()?.token;
        // Analysed at 100 buckets a second, as if it were being downloaded.
        let known = d
            .loaded
            .map_or(0, |t| t.elapsed().as_millis() as usize / 10)
            .min(400);
        let peaks = (0..400)
            .map(|i| {
                let x = i as f32;
                let swell = 0.55 + 0.45 * (x / 23.0).sin();
                if i < known {
                    (swell * (0.6 + 0.4 * (x / 3.7).sin())).abs()
                } else {
                    0.0
                }
            })
            .collect();
        Some(Arc::new(Waveform {
            token,
            peaks,
            known,
        }))
    }
    fn samples(&self, out: &mut [f32]) {
        out.fill(0.0);
        if self.deck().state != PlayState::Playing {
            return;
        }
        let t = self.started.elapsed().as_secs_f32();
        // A few tones that wander in pitch and loudness.
        let tones: Vec<(f32, f32)> = (0..6)
            .map(|k| {
                let k = k as f32;
                let frequency = 70.0 * 2.3_f32.powf(k) * (1.0 + 0.25 * (t * (0.7 + k * 0.2)).sin());
                let amplitude = 0.22 / (1.0 + k * 0.5) * (0.6 + 0.4 * (t * (2.0 + k)).sin());
                (frequency, amplitude)
            })
            .collect();
        for (i, s) in out.iter_mut().enumerate() {
            let time = t + i as f32 / 44_100.0;
            *s = tones
                .iter()
                .map(|(f, a)| a * (std::f32::consts::TAU * f * time).sin())
                .sum();
        }
    }
}

fn main() -> std::io::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let (events, receiver) = mpsc::channel();
    let player = FakePlayer {
        deck: Mutex::new(Deck {
            volume: 0.8,
            ..Deck::default()
        }),
        events,
        started: Instant::now(),
    };
    let memory = rusonic_cli_tui::Memory {
        settings: Default::default(),
        still: false,
        art: None,
        about: Default::default(),
        themes: Vec::new(),
        warnings: Vec::new(),
        keys: Default::default(),
        save: Box::new(|_| {}),
        queue: Default::default(),
    };
    rusonic_cli_tui::Screen::open(rusonic_cli_domain::Lang::Es)?.run(
        Arc::new(Library),
        Arc::new(player),
        receiver,
        runtime.handle().clone(),
        None,
        memory,
    )
}
