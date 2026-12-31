//! The queue of the last session: `queue.json` in the state directory.
//!
//! It holds song data only, never a password or a signed URL, and belongs to
//! one account of one server.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rusonic_cli_app::Snapshot;
use rusonic_cli_domain::{AlbumId, ArtistId, CoverId, MAX_RATING, Mark, ReplayGain, Song, SongId};
use rusonic_cli_tui::QueueMemory;
use serde_json::{Value, json};

use crate::saved::without_credentials;

const FILE: &str = "queue.json";
const VERSION: u64 = 1;
/// Far more than any queue takes; anything larger is not ours.
const MAX_FILE: u64 = 64 * 1024 * 1024;

/// Whose queue it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Account {
    server: String,
    user: String,
}

impl Account {
    pub(crate) fn new(url: &str, user: &str) -> Self {
        let url = without_credentials(url);
        let url = url.split(['?', '#']).next().unwrap_or_default();
        Self {
            server: url.trim_end_matches('/').to_owned(),
            user: user.to_owned(),
        }
    }
}

/// The file is there but cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unreadable;

fn encode(saved: &Snapshot, account: &Account) -> Vec<u8> {
    let songs: Vec<Value> = saved.songs.iter().map(encode_song).collect();
    json!({
        "version": VERSION,
        "server": account.server,
        "user": account.user,
        "current": saved.current,
        "position_ms": u64::try_from(saved.position.as_millis()).unwrap_or(u64::MAX),
        "order": saved.order[..],
        "songs": songs,
    })
    .to_string()
    .into_bytes()
}

fn encode_song(song: &Song) -> Value {
    let gain = &song.replay_gain;
    let mut fields = json!({
        "id": song.id.as_str(),
        "title": song.title,
        "artist": song.artist,
        "album": song.album,
        "album_id": song.album_id.as_ref().map(AlbumId::as_str),
        "cover": song.cover.as_ref().map(CoverId::as_str),
        "track": song.track,
        "disc": song.disc,
        "year": song.year,
        "duration": song.duration.map(|d| d.as_secs()),
        "suffix": song.suffix,
        "bit_rate": song.bit_rate,
        "track_gain": gain.track_gain,
        "track_peak": gain.track_peak,
        "album_gain": gain.album_gain,
        "album_peak": gain.album_peak,
        "fallback_gain": gain.fallback_gain,
        "artist_id": song.artist_id.as_ref().map(ArtistId::as_str),
        // As last known here: another client may have changed them since.
        "starred": song.mark.starred.then_some(true),
        "rating": song.mark.rating,
    });
    if let Value::Object(fields) = &mut fields {
        fields.retain(|_, value| !value.is_null());
    }
    fields
}

fn decode_song(value: &Value) -> Option<Song> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    let number = |key: &str| value[key].as_u64().and_then(|n| u32::try_from(n).ok());
    let gain = |key: &str| {
        let found = value[key].as_f64().map(|n| n as f32);
        found.filter(|n| n.is_finite())
    };
    Some(Song {
        id: SongId(text("id")?),
        title: text("title")?,
        artist: text("artist"),
        album: text("album"),
        album_id: text("album_id").map(AlbumId),
        cover: text("cover").map(CoverId),
        track: number("track"),
        disc: number("disc"),
        year: number("year"),
        duration: value["duration"].as_u64().map(Duration::from_secs),
        suffix: text("suffix"),
        bit_rate: number("bit_rate"),
        replay_gain: ReplayGain {
            track_gain: gain("track_gain"),
            track_peak: gain("track_peak"),
            album_gain: gain("album_gain"),
            album_peak: gain("album_peak"),
            fallback_gain: gain("fallback_gain"),
        },
        // Files written before these fields were kept have none of them.
        artist_id: text("artist_id").map(ArtistId),
        mark: Mark {
            starred: value["starred"].as_bool().unwrap_or(false),
            rating: number("rating")
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| (1..=MAX_RATING).contains(n)),
        },
    })
}

/// The queue in `bytes`; `None` if it is someone else's.
fn decode(bytes: &[u8], account: &Account) -> Result<Option<Snapshot>, Unreadable> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| Unreadable)?;
    if value["version"].as_u64() != Some(VERSION) {
        return Err(Unreadable);
    }
    let owner = (value["server"].as_str(), value["user"].as_str());
    if owner != (Some(&account.server), Some(&account.user)) {
        return Ok(None);
    }
    let songs = value["songs"].as_array().ok_or(Unreadable)?;
    let songs: Option<Vec<Song>> = songs.iter().map(decode_song).collect();
    let index = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    let order = value["order"].as_array().ok_or(Unreadable)?;
    let order: Option<Vec<usize>> = order.iter().map(index).collect();
    Ok(Some(Snapshot {
        songs: songs.ok_or(Unreadable)?.into(),
        order: order.ok_or(Unreadable)?.into(),
        current: index(&value["current"]),
        position: Duration::from_millis(value["position_ms"].as_u64().ok_or(Unreadable)?),
    }))
}

fn load(path: &Path, account: &Account) -> Result<Option<Snapshot>, Unreadable> {
    let found = match fs::metadata(path) {
        Ok(found) => found,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Unreadable),
    };
    if !found.is_file() || found.len() > MAX_FILE {
        return Err(Unreadable);
    }
    decode(&fs::read(path).map_err(|_| Unreadable)?, account)
}

/// Replaces the file all at once, readable by its owner only.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
    let _ = fs::remove_file(&temporary);
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Writes on its own thread, so that a long queue never holds up the screen.
/// Dropping it waits for the last write.
struct Writer {
    queue: Option<Sender<Snapshot>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    fn new(path: PathBuf, account: Account) -> Self {
        let (queue, saved) = mpsc::channel::<Snapshot>();
        let thread = thread::spawn(move || {
            while let Ok(mut latest) = saved.recv() {
                while let Ok(later) = saved.try_recv() {
                    latest = later;
                }
                // Failing to remember is not worth interrupting the music.
                let _ = write(&path, &encode(&latest, &account));
            }
        });
        Self {
            queue: Some(queue),
            thread: Some(thread),
        }
    }

    fn send(&self, saved: Snapshot) {
        if let Some(queue) = &self.queue {
            let _ = queue.send(saved);
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.queue = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The interface's memory of the queue, kept in the state directory `dir`.
/// The second value says there was a file that could not be used.
pub(crate) fn memory(dir: Option<PathBuf>, account: Option<Account>) -> (QueueMemory, bool) {
    let (Some(dir), Some(account)) = (dir, account) else {
        return (QueueMemory::default(), false);
    };
    let path = dir.join(FILE);
    let (saved, unreadable) = match load(&path, &account) {
        Ok(saved) => (saved, false),
        Err(Unreadable) => (None, true),
    };
    let writer = Writer::new(path, account);
    let memory = QueueMemory {
        saved,
        save: Some(Box::new(move |saved| writer.send(saved))),
    };
    (memory, unreadable)
}

#[cfg(test)]
mod tests;
