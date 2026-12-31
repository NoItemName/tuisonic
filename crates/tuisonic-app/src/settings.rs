use std::collections::BTreeSet;

use tuisonic_domain::{Browse, GainMode, PlayState};

use crate::{Motion, Repeat, Snapshot, State, Viz};

/// The choices remembered from one session to the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// Volume, from 0.0 to 1.0.
    pub volume: f32,
    /// Shuffled playback.
    pub shuffle: bool,
    /// Repeat mode.
    pub repeat: Repeat,
    /// The library panel is hidden.
    pub hide_sidebar: bool,
    /// The stage is hidden.
    pub hide_stage: bool,
    /// The cover is switched off.
    pub hide_cover: bool,
    /// The words being sung are not shown on the stage.
    pub hide_words: bool,
    /// Visualiser mode.
    pub viz: Viz,
    /// Animation level.
    pub motion: Motion,
    /// Pinned character; `None` means random.
    pub character: Option<String>,
    /// Pinned scene; `None` means random.
    pub scene: Option<String>,
    /// How the library is browsed.
    pub browse: Browse,
    /// The mode picked with the toggle, now or in an earlier session. Only
    /// this is remembered; `None` leaves the choice to the configuration.
    pub chosen_browse: Option<Browse>,
    /// Ids of the library roots left out of the library.
    pub hidden_folders: BTreeSet<String>,
    /// Chosen theme; `None` means the default one.
    pub theme: Option<String>,
    /// How ReplayGain levels the songs.
    pub replaygain: GainMode,
    /// The mode picked in the panel; `None` leaves it to the configuration.
    pub chosen_replaygain: Option<GainMode>,
    /// Plays are told to the server.
    pub scrobble: bool,
    /// The switch set in the panel; `None` leaves it to the configuration.
    pub chosen_scrobble: Option<bool>,
}

impl State {
    /// Brings back the queue of an earlier session, paused where it was.
    /// Nothing is asked of the player until the user plays.
    pub fn restore_queue(&mut self, saved: &Snapshot) {
        self.queue.restore(saved);
        self.queue_cursor = self.queue.current.unwrap_or(0);
        let Some(entry) = self.queue.current_entry() else {
            return;
        };
        let (token, duration) = (entry.token, entry.song.duration);
        let position = duration.map_or(saved.position, |d| saved.position.min(d));
        self.held = Some((token, position));
        self.status.state = PlayState::Paused;
        self.status.token = Some(token);
        self.status.position = position;
        self.status.duration = duration;
    }

    /// Starts from remembered choices. The pinned art is not part of the state.
    pub fn apply(&mut self, settings: &Settings) {
        self.status.volume = settings.volume;
        self.queue.shuffle = settings.shuffle;
        self.queue.repeat = settings.repeat;
        self.hide_sidebar = settings.hide_sidebar;
        self.hide_stage = settings.hide_stage;
        self.hide_cover = settings.hide_cover;
        self.hide_words = settings.hide_words;
        self.viz = settings.viz;
        self.motion = settings.motion;
        self.browse = settings.browse;
        self.chosen_browse = settings.chosen_browse;
        self.hidden_folders.clone_from(&settings.hidden_folders);
        self.theme.clone_from(&settings.theme);
        self.replaygain = settings.replaygain;
        self.chosen_replaygain = settings.chosen_replaygain;
        self.scrobble = settings.scrobble;
        self.chosen_scrobble = settings.chosen_scrobble;
    }

    /// The current choices, with the pinned character and scene.
    pub fn settings(&self, [character, scene]: [Option<String>; 2]) -> Settings {
        Settings {
            volume: self.status.volume,
            shuffle: self.queue.shuffle,
            repeat: self.queue.repeat,
            hide_sidebar: self.hide_sidebar,
            hide_stage: self.hide_stage,
            hide_cover: self.hide_cover,
            hide_words: self.hide_words,
            viz: self.viz,
            motion: self.motion,
            character,
            scene,
            browse: self.browse,
            chosen_browse: self.chosen_browse,
            hidden_folders: self.hidden_folders.clone(),
            theme: self.theme.clone(),
            replaygain: self.replaygain,
            chosen_replaygain: self.chosen_replaygain,
            scrobble: self.scrobble,
            chosen_scrobble: self.chosen_scrobble,
        }
    }
}
