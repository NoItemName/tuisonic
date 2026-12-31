//! Lo que hace falta para dejar afuera las raíces ocultas de la biblioteca.
//!
//! La API acepta un solo `musicFolderId` por pedido, así que con varias raíces
//! visibles se pide una vez por raíz y se combina. Y no alcanza con pasarlo:
//! Airsonic lo ignora en `getArtists`, `getArtist` y `getAlbum` no lo tienen y
//! otros servidores no lo miran nunca. Por eso, además, se recorren las raíces
//! ocultas ([`Hidden`]) y lo que hay adentro se saca de cada respuesta. Para
//! los artistas se arma el [`Catalogue`] de álbumes visibles.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rand::seq::SliceRandom;
use rusonic_cli_domain::{Album, AlbumId, Artist, ArtistId, Directory, FolderId, Song, SongId};

/// Lo que guarda un mutex, aunque otro hilo haya entrado en pánico con él.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lo que hay dentro de las raíces ocultas.
#[derive(Default)]
pub(crate) struct Hidden {
    folders: HashSet<FolderId>,
    songs: HashSet<SongId>,
    /// Cuántas canciones ocultas tiene cada álbum.
    albums: HashMap<AlbumId, u32>,
}

impl Hidden {
    /// Anota lo que hay en una carpeta y deja en `pending` las que faltan leer.
    pub(crate) fn take(&mut self, directory: Directory, pending: &mut Vec<FolderId>) {
        for song in directory.songs {
            if self.songs.insert(song.id)
                && let Some(album) = song.album_id
            {
                *self.albums.entry(album).or_insert(0) += 1;
            }
        }
        for folder in directory.folders {
            if self.folders.insert(folder.id.clone()) {
                pending.push(folder.id);
            }
        }
    }

    pub(crate) fn no_songs(&self) -> bool {
        self.songs.is_empty()
    }

    pub(crate) fn has_folder(&self, id: &str) -> bool {
        self.folders.contains(&FolderId(id.to_owned()))
    }

    pub(crate) fn has_song(&self, song: &Song) -> bool {
        self.songs.contains(&song.id)
    }

    /// Si no le queda nada visible. Un álbum repartido entre raíces se muestra;
    /// sin saber cuántas canciones tiene, alcanza con una oculta.
    pub(crate) fn has_whole_album(&self, album: &Album) -> bool {
        self.albums
            .get(&album.id)
            .is_some_and(|hidden| album.song_count.is_none_or(|all| *hidden >= all))
    }
}

/// Los álbumes de las raíces visibles.
pub(crate) struct Catalogue {
    /// Las raíces con las que se armó.
    pub(crate) roots: Vec<String>,
    /// Por nombre, sin distinguir mayúsculas.
    pub(crate) albums: Vec<Album>,
    ids: HashSet<AlbumId>,
    names: HashSet<String>,
    by_artist: HashMap<ArtistId, u32>,
    artist_names: HashSet<String>,
}

impl Catalogue {
    pub(crate) fn new(roots: Vec<String>, found: Vec<Vec<Album>>) -> Self {
        let mut albums = interleave(found, |a| (a.id.clone(), a.artist_id.clone()));
        albums.sort_by_cached_key(|a| (a.name.to_lowercase(), a.id.clone()));
        let mut by_artist = HashMap::new();
        for id in albums.iter().filter_map(|a| a.artist_id.clone()) {
            *by_artist.entry(id).or_insert(0) += 1;
        }
        Self {
            roots,
            ids: albums.iter().map(|a| a.id.clone()).collect(),
            names: albums.iter().map(|a| a.name.clone()).collect(),
            artist_names: albums.iter().filter_map(|a| a.artist.clone()).collect(),
            by_artist,
            albums,
        }
    }

    pub(crate) fn has_album(&self, id: &AlbumId) -> bool {
        self.ids.contains(id)
    }

    /// Los artistas con algún álbum visible, contando solo esos.
    pub(crate) fn artists(&self, all: Vec<Artist>) -> Vec<Artist> {
        all.into_iter()
            .filter_map(|mut artist| {
                if let Some(count) = self.by_artist.get(&artist.id) {
                    artist.album_count = Some(*count);
                } else if !self.artist_names.contains(&artist.name) {
                    return None;
                }
                Some(artist)
            })
            .collect()
    }

    /// Si la canción es de un álbum visible. Sin id de álbum se va por nombre.
    pub(crate) fn has_song(&self, song: &Song) -> bool {
        match &song.album_id {
            Some(id) => self.has_album(id),
            None => song.album.as_ref().is_some_and(|n| self.names.contains(n)),
        }
    }
}

/// Junta las listas de cada raíz turnándose, para que un tope posterior no deje
/// afuera a las últimas, y sin repetidos.
pub(crate) fn interleave<T, K: Eq + Hash>(lists: Vec<Vec<T>>, key: impl Fn(&T) -> K) -> Vec<T> {
    let mut seen = HashSet::new();
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut all = Vec::new();
    loop {
        let mut any = false;
        for item in lists.iter_mut().filter_map(Iterator::next) {
            any = true;
            if seen.insert(key(&item)) {
                all.push(item);
            }
        }
        if !any {
            return all;
        }
    }
}

pub(crate) fn shuffle<T>(items: &mut [T]) {
    items.shuffle(&mut rand::rng());
}
