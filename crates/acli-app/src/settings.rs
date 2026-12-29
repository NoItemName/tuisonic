use std::collections::BTreeSet;

use acli_domain::{Browse, GainMode};

use crate::{Motion, Repeat, State, Viz};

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
}

impl State {
    /// Starts from remembered choices. The pinned art is not part of the state.
    pub fn apply(&mut self, settings: &Settings) {
        self.status.volume = settings.volume;
        self.queue.shuffle = settings.shuffle;
        self.queue.repeat = settings.repeat;
        self.hide_sidebar = settings.hide_sidebar;
        self.hide_stage = settings.hide_stage;
        self.hide_cover = settings.hide_cover;
        self.viz = settings.viz;
        self.motion = settings.motion;
        self.browse = settings.browse;
        self.chosen_browse = settings.chosen_browse;
        self.hidden_folders.clone_from(&settings.hidden_folders);
        self.theme.clone_from(&settings.theme);
        self.replaygain = settings.replaygain;
        self.chosen_replaygain = settings.chosen_replaygain;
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
        }
    }
}
