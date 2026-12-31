//! Writing playlists without losing songs.
//!
//! Every write reads the list first and again afterwards. Rewriting a whole
//! list is one request: it is never split, so it cannot be left half done.

use std::collections::HashSet;

use rusonic_cli_domain::{
    MusicSource, Playlist, PlaylistEdit, PlaylistId, PlaylistJob, PlaylistNow, PlaylistReport,
    PlaylistResult, Reason, Song, SongId, SourceError,
};
use serde_json::Value;

use crate::SubsonicSource;
use crate::map::{self, child};

/// A playlist as just read.
struct Read {
    playlist: Playlist,
    songs: Vec<Song>,
    /// Every entry the server counts is among `songs`.
    complete: bool,
}

/// Whether the server counts no more entries than it shows. Some leave out
/// what is missing from the library but still count it: writing the list back
/// would drop it.
fn all_shown(playlist: &Playlist, songs: &[Song]) -> bool {
    playlist
        .song_count
        .is_none_or(|n| usize::try_from(n) == Ok(songs.len()))
}

/// What a failed write means when the list was read and had not changed: with
/// no answer at all, the request may still be on its way.
fn unchanged(error: Option<SourceError>) -> PlaylistResult {
    match error {
        Some(error @ SourceError::Network(_)) => PlaylistResult::Unconfirmed(error),
        error => PlaylistResult::NotApplied(error),
    }
}

impl Read {
    fn ids(&self) -> Vec<SongId> {
        self.songs.iter().map(|s| s.id.clone()).collect()
    }

    fn report(self, result: PlaylistResult) -> PlaylistReport {
        PlaylistReport {
            result,
            now: PlaylistNow::Holds {
                playlist: self.playlist,
                songs: self.songs,
            },
        }
    }
}

/// What became of a write request.
enum Sent {
    /// The server said yes, with this.
    Answered(Value),
    /// It could not be sent whole: nothing happened.
    TooLong,
    /// It failed; it may or may not have been applied.
    Failed(SourceError),
}

fn report(result: PlaylistResult, now: PlaylistNow) -> PlaylistReport {
    PlaylistReport { result, now }
}

impl SubsonicSource {
    async fn read_playlist(&self, id: &PlaylistId) -> Result<Read, SourceError> {
        let value = self.http.get("getPlaylist", &[("id", id.as_str())]).await?;
        let found = child(&value, "playlist");
        let playlist = map::playlist(found, self.http.username())
            .ok_or(SourceError::Decode(Reason::MissingResponse))?;
        let songs = map::songs(found, "entry");
        // An entry that cannot be read would be lost as much as a hidden one.
        let complete =
            songs.len() == map::list(found, "entry").len() && all_shown(&playlist, &songs);
        Ok(Read {
            playlist,
            songs,
            complete,
        })
    }

    /// Sends a write whole: in the address if it fits, else as a form, which
    /// not every server takes.
    async fn send_write(&self, endpoint: &str, params: &[(&str, &str)]) -> Sent {
        let limit = self.profile().max_url();
        let answer = if self.http.length(endpoint, params) <= limit {
            self.http.get(endpoint, params).await
        } else {
            match self.http.post(endpoint, params).await {
                // What a server without forms answers.
                Err(
                    SourceError::Unsupported
                    | SourceError::Auth
                    | SourceError::Server {
                        code: 10 | 403 | 405 | 413 | 414 | 415,
                        ..
                    },
                ) => return Sent::TooLong,
                answer => answer,
            }
        };
        match answer {
            Ok(value) => Sent::Answered(value),
            Err(error) => Sent::Failed(crate::profile::forbidden(error)),
        }
    }

    /// Reads the list again and says whether it holds `wanted`.
    async fn check(
        &self,
        id: &PlaylistId,
        before: Read,
        wanted: &[SongId],
        sent: Sent,
    ) -> PlaylistReport {
        let error = match sent {
            Sent::TooLong => return before.report(PlaylistResult::TooLong),
            Sent::Answered(_) => None,
            Sent::Failed(error) => Some(error),
        };
        let after = match self.read_playlist(id).await {
            Ok(after) => after,
            Err(why) => return report(PlaylistResult::Unconfirmed(why), PlaylistNow::Unknown),
        };
        let found = after.ids();
        let result = if found == wanted {
            PlaylistResult::Done
        } else if found == before.ids() {
            unchanged(error)
        } else {
            PlaylistResult::Mismatch
        };
        after.report(result)
    }

    /// Replaces the whole content of a list with `wanted`.
    async fn replace(&self, id: &PlaylistId, before: Read, wanted: &[SongId]) -> PlaylistReport {
        let mut params = vec![("playlistId", id.as_str())];
        params.extend(wanted.iter().map(|song| ("songId", song.as_str())));
        let sent = self.send_write("createPlaylist", &params).await;
        self.check(id, before, wanted, sent).await
    }

    /// Asks for the change with `updatePlaylist`, which cannot lose the rest.
    /// Some servers say yes and ignore it: then the whole list is sent.
    async fn update_or_replace(
        &self,
        id: &PlaylistId,
        before: Read,
        wanted: Vec<SongId>,
        params: &[(&str, &str)],
    ) -> PlaylistReport {
        let sent = self.send_write("updatePlaylist", params).await;
        // Only after a yes: a failed request may still be on its way.
        let answered = matches!(sent, Sent::Answered(_));
        let checked = self.check(id, before, &wanted, sent).await;
        match checked {
            PlaylistReport {
                result: PlaylistResult::NotApplied(_),
                now: PlaylistNow::Holds { playlist, songs },
            } if answered && all_shown(&playlist, &songs) => {
                let now = Read {
                    playlist,
                    songs,
                    complete: true,
                };
                self.replace(id, now, &wanted).await
            }
            other => other,
        }
    }

    async fn rename(
        &self,
        id: &PlaylistId,
        before: Read,
        name: &str,
    ) -> Result<PlaylistReport, SourceError> {
        let params = [("playlistId", id.as_str()), ("name", name)];
        let error = match self.send_write("updatePlaylist", &params).await {
            Sent::TooLong => return Ok(before.report(PlaylistResult::TooLong)),
            Sent::Answered(_) => None,
            Sent::Failed(error) => Some(error),
        };
        let after = match self.read_playlist(id).await {
            Ok(after) => after,
            Err(why) => {
                return Ok(report(
                    PlaylistResult::Unconfirmed(why),
                    PlaylistNow::Unknown,
                ));
            }
        };
        let same_songs = after.ids() == before.ids();
        let result = if same_songs && after.playlist.name == name {
            PlaylistResult::Done
        } else if same_songs && after.playlist.name == before.playlist.name {
            unchanged(error)
        } else {
            PlaylistResult::Mismatch
        };
        Ok(after.report(result))
    }

    async fn delete(&self, id: &PlaylistId, before: Read) -> PlaylistReport {
        let params = [("id", id.as_str())];
        let error = match self.send_write("deletePlaylist", &params).await {
            Sent::TooLong => return before.report(PlaylistResult::TooLong),
            Sent::Answered(_) => None,
            Sent::Failed(error) => Some(error),
        };
        // The list of lists tells better than the error of a missing one,
        // which changes from server to server.
        match self.playlists().await {
            Err(why) => report(PlaylistResult::Unconfirmed(why), PlaylistNow::Unknown),
            Ok(all) if all.iter().any(|p| p.id == *id) => before.report(unchanged(error)),
            Ok(_) => report(PlaylistResult::Done, PlaylistNow::Gone),
        }
    }

    async fn create(&self, name: &str, songs: &[SongId]) -> Result<PlaylistReport, SourceError> {
        // To tell the new one apart if the server does not say which it is.
        let known: HashSet<PlaylistId> =
            self.playlists().await?.into_iter().map(|p| p.id).collect();
        let mut params = vec![("name", name)];
        params.extend(songs.iter().map(|song| ("songId", song.as_str())));
        let (value, error) = match self.send_write("createPlaylist", &params).await {
            Sent::TooLong => return Ok(report(PlaylistResult::TooLong, PlaylistNow::Unknown)),
            Sent::Answered(value) => (value, None),
            Sent::Failed(error) => (Value::Null, Some(error)),
        };
        let answered = map::playlist(child(&value, "playlist"), self.http.username())
            .map(|p| p.id)
            .filter(|id| !known.contains(id));
        let candidates = match answered {
            Some(id) => vec![id],
            None => match self.playlists().await {
                Ok(all) => all
                    .into_iter()
                    .filter(|p| p.name == name && !p.read_only && !known.contains(&p.id))
                    .map(|p| p.id)
                    .collect(),
                Err(why) => {
                    return Ok(report(
                        PlaylistResult::Unconfirmed(why),
                        PlaylistNow::Unknown,
                    ));
                }
            },
        };
        let mut other = None;
        for id in candidates {
            match self.read_playlist(&id).await {
                Ok(found) if found.ids() == songs => {
                    return Ok(found.report(PlaylistResult::Done));
                }
                Ok(found) => other = Some(found.report(PlaylistResult::Mismatch)),
                Err(why) => {
                    return Ok(report(
                        PlaylistResult::Unconfirmed(why),
                        PlaylistNow::Unknown,
                    ));
                }
            }
        }
        Ok(other.unwrap_or_else(|| report(unchanged(error), PlaylistNow::Unknown)))
    }

    async fn edit(
        &self,
        id: &PlaylistId,
        edit: &PlaylistEdit,
    ) -> Result<PlaylistReport, SourceError> {
        let before = self.read_playlist(id).await?;
        if before.playlist.read_only {
            return Ok(before.report(PlaylistResult::ReadOnly));
        }
        let ids = before.ids();
        // Changing the songs of a list not fully shown would lose the others.
        let songs_edit = matches!(
            edit,
            PlaylistEdit::Add(_) | PlaylistEdit::Remove { .. } | PlaylistEdit::Move { .. }
        );
        if songs_edit && !before.complete {
            return Ok(before.report(PlaylistResult::HiddenSongs));
        }
        Ok(match edit {
            PlaylistEdit::Add(added) => {
                let wanted = ids.into_iter().chain(added.iter().cloned()).collect();
                let mut params = vec![("playlistId", id.as_str())];
                params.extend(added.iter().map(|song| ("songIdToAdd", song.as_str())));
                self.update_or_replace(id, before, wanted, &params).await
            }
            PlaylistEdit::Remove { seen, index } => {
                if ids != *seen || *index >= ids.len() {
                    return Ok(before.report(PlaylistResult::Changed));
                }
                let mut wanted = ids;
                wanted.remove(*index);
                let index = index.to_string();
                let params = [
                    ("playlistId", id.as_str()),
                    ("songIndexToRemove", index.as_str()),
                ];
                self.update_or_replace(id, before, wanted, &params).await
            }
            PlaylistEdit::Move { seen, from, to } => {
                if ids != *seen || *from >= ids.len() || *to >= ids.len() {
                    return Ok(before.report(PlaylistResult::Changed));
                }
                let mut wanted = ids.clone();
                let moved = wanted.remove(*from);
                wanted.insert(*to, moved);
                if wanted == ids {
                    // Swapping two copies of a song changes nothing.
                    return Ok(before.report(PlaylistResult::Done));
                }
                self.replace(id, before, &wanted).await
            }
            PlaylistEdit::Rename { seen, name } => {
                if before.playlist.name != *seen {
                    return Ok(before.report(PlaylistResult::Changed));
                }
                self.rename(id, before, name).await?
            }
            PlaylistEdit::Delete {
                seen_name,
                seen_count,
                seen,
            } => {
                let count = u32::try_from(before.songs.len()).ok();
                let counted = before.playlist.song_count.or(count);
                if before.playlist.name != *seen_name
                    || seen_count.is_some_and(|n| Some(n) != counted)
                    || seen.as_ref().is_some_and(|seen| *seen != ids)
                {
                    return Ok(before.report(PlaylistResult::Changed));
                }
                self.delete(id, before).await
            }
        })
    }

    pub(crate) async fn write(&self, job: PlaylistJob) -> Result<PlaylistReport, SourceError> {
        match job {
            PlaylistJob::Create { name, songs } => self.create(&name, &songs).await,
            PlaylistJob::Edit { id, edit, .. } => self.edit(&id, &edit).await,
        }
    }
}
