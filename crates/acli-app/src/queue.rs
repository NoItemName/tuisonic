use acli_domain::Song;

/// Repeat mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    /// Stop after the last track.
    #[default]
    Off,
    /// Start over after the last track.
    All,
    /// Repeat the current track.
    One,
}

/// One queued song.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Unique id of this entry, used as the player token.
    pub token: u64,
    /// The song.
    pub song: Song,
}

/// The play queue.
#[derive(Debug, Default)]
pub struct Queue {
    /// Entries in display order.
    pub entries: Vec<Entry>,
    /// Index of the current entry.
    pub current: Option<usize>,
    /// Whether playback order is shuffled.
    pub shuffle: bool,
    /// Repeat mode.
    pub repeat: Repeat,
    /// Tokens in playback order.
    order: Vec<u64>,
    /// Tokens that failed to load; automatic advance passes over them.
    broken: Vec<u64>,
    last_token: u64,
    seed: u64,
}

impl Queue {
    /// Sets the shuffle random seed.
    pub fn set_seed(&mut self, seed: u64) {
        self.seed = seed | 1;
    }

    fn random(&mut self, below: usize) -> usize {
        let mut x = self.seed.max(1);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed = x;
        (x % below.max(1) as u64) as usize
    }

    fn entry(&mut self, song: Song) -> Entry {
        self.last_token += 1;
        Entry {
            token: self.last_token,
            song,
        }
    }

    /// The current entry.
    pub fn current_entry(&self) -> Option<&Entry> {
        self.current.and_then(|i| self.entries.get(i))
    }

    /// Index of the entry with `token`.
    pub fn index_of(&self, token: u64) -> Option<usize> {
        self.entries.iter().position(|e| e.token == token)
    }

    /// Rebuilds the playback order, keeping the current track first when shuffling.
    pub fn reorder(&mut self) {
        self.order = self.entries.iter().map(|e| e.token).collect();
        if !self.shuffle {
            return;
        }
        for i in (1..self.order.len()).rev() {
            let j = self.random(i + 1);
            self.order.swap(i, j);
        }
        if let Some(token) = self.current_entry().map(|e| e.token)
            && let Some(p) = self.order.iter().position(|t| *t == token)
        {
            self.order.swap(0, p);
        }
    }

    /// Replaces the queue and makes `index` current.
    pub fn replace(&mut self, songs: Vec<Song>, index: usize) {
        self.entries = songs.into_iter().map(|s| self.entry(s)).collect();
        self.current = (index < self.entries.len()).then_some(index);
        self.reorder();
    }

    /// Adds songs at the end, or right after the current track when `next`.
    pub fn insert(&mut self, songs: Vec<Song>, next: bool) {
        let new: Vec<Entry> = songs.into_iter().map(|s| self.entry(s)).collect();
        let tokens: Vec<u64> = new.iter().map(|e| e.token).collect();
        let current = self.current_entry().map(|e| e.token);
        let at = match self.current {
            Some(i) if next => i + 1,
            _ => self.entries.len(),
        };
        self.entries.splice(at..at, new);
        let order_at = current
            .filter(|_| next)
            .and_then(|t| self.order.iter().position(|o| *o == t))
            .map_or(self.order.len(), |p| p + 1);
        self.order.splice(order_at..order_at, tokens);
    }

    /// Removes an entry. Returns true when it was the current one, in which case
    /// the current index moves to the track that would have followed.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.entries.len() {
            return false;
        }
        let was_current = self.current == Some(index);
        let following = self.step(1, true).filter(|i| *i != index);
        let next_token = following.and_then(|i| self.entries.get(i)).map(|e| e.token);
        let token = self.entries.remove(index).token;
        self.order.retain(|t| *t != token);
        if was_current {
            self.current = next_token.and_then(|t| self.index_of(t));
        } else if let Some(c) = self.current.filter(|c| *c > index) {
            self.current = Some(c - 1);
        }
        was_current
    }

    /// Makes automatic advance pass over the entry with `token`.
    pub fn mark_broken(&mut self, token: u64) {
        self.broken.push(token);
    }

    /// Forgets the failed entries.
    pub fn clear_broken(&mut self) {
        self.broken.clear();
    }

    /// Index `delta` steps away in playback order. `manual` ignores repeat-one.
    pub fn step(&self, delta: isize, manual: bool) -> Option<usize> {
        let current = self.current_entry()?;
        if self.repeat == Repeat::One && !manual {
            return self.current;
        }
        let pos = self.order.iter().position(|t| *t == current.token)? as isize;
        let len = self.order.len() as isize;
        let mut to = pos + delta;
        if to < 0 || to >= len {
            if self.repeat == Repeat::Off {
                return None;
            }
            to = to.rem_euclid(len);
        }
        if !manual {
            while self
                .order
                .get(to as usize)
                .is_some_and(|t| self.broken.contains(t))
            {
                to += delta.signum();
                if to >= len && self.repeat != Repeat::Off && self.broken.len() < self.order.len() {
                    to = 0;
                }
            }
        }
        self.index_of(*self.order.get(to as usize)?)
    }

    /// The entry that should follow the current one without user action.
    pub fn following(&self) -> Option<&Entry> {
        self.step(1, false).and_then(|i| self.entries.get(i))
    }
}
